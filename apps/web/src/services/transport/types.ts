export type AccountSyncStatus = "idle" | "syncing" | "error" | "authExpired";

export type UrgencyLevel = "instant" | "digest" | "silent";

export type ApprovalProposalKind =
  | "expungeMessages"
  | "bulkCrossCategoryDelete"
  | "highRiskUnsubscribe"
  | "highRiskRuleChange";

export type ApprovalProposalSource =
  | "mcpClient"
  | "daemonDistill"
  | "bulkCleanup"
  | "userWorkflow"
  | (string & {});

export interface DaemonStatus {
  connected: boolean;
  daemonVersion: string;
  rssBytes: number;
  activeAccounts: number;
  nextDistillationAt: string | null;
  pendingApprovalCount: number;
}

export interface AccountSummary {
  id: string;
  email: string;
  displayName: string;
  providerId: string;
  syncStatus: AccountSyncStatus;
  unreadCount: number;
  lastSyncAt: string | null;
  lastError?: string | null;
}

export interface CategorySummary {
  id: string;
  name: string;
  defaultUrgency: UrgencyLevel;
  unreadCount: number;
  totalCount: number;
  colorToken: string;
}

export interface ApprovalProposalSummary {
  id: string;
  kind: ApprovalProposalKind | (string & {});
  title: string;
  affectedCount: number;
  source: ApprovalProposalSource;
  createdAt: string;
  scheduledWindow: string | null;
}

export interface AiRoutingStatus {
  decisionProvider: string;
  generativeProvider: string;
  /**
   * 30-day L0 hard-rule interception rate expressed as a normalized ratio in `[0, 1]`
   * (e.g. `0.742` represents `74.2%`).
   */
  l0HitRate30d: number;
  aiCalls30d: number;
}

export type CredentialKind =
  | "mailPassword"
  | "mailOauthToken"
  | "aiApiKey"
  | "custom";

export interface CredentialSummary {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
  updatedAt: string;
  configured: boolean;
}

export interface SaveCredentialInput {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
  secret: string;
}

export interface DeleteCredentialInput {
  id: string;
}

export interface DeleteCredentialResult {
  deleted: boolean;
}

export type ProviderRegion = "overseas" | "china" | "custom";

export type AccountAuthMode = "oauth2Pkce" | "appPassword" | "basicTls";

export interface DetectMailProviderInput {
  email: string;
}

export interface ProviderDetection {
  providerId: string;
  displayName: string;
  region: ProviderRegion;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  recommendedAuth: AccountAuthMode;
  requiresRfc2971Id: boolean;
  maxConcurrentConnections: number;
  setupHint: string;
}

export interface CreateAccountInput {
  email: string;
  displayName: string;
  providerId?: string;
  authMode: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
  secret: string;
}

export interface TriggerAccountSyncInput {
  accountId?: string;
}

export interface AccountSyncError {
  accountId: string;
  message: string;
}

export interface TriggerAccountSyncResult {
  syncedAccounts: number;
  fetchedMessages: number;
  errors: AccountSyncError[];
}

export interface ListMessagesInput {
  accountId?: string;
  categoryId?: string;
  unreadOnly?: boolean;
  limit?: number;
  offset?: number;
}

export interface MessageSummary {
  id: string;
  accountId: string;
  threadId: string;
  fromName: string;
  fromEmail: string;
  subject: string;
  snippet: string;
  categoryId: string;
  urgency: string;
  isRead: boolean;
  isStarred: boolean;
  hasAttachments: boolean;
  receivedAt: string;
}

export interface ListMessagesResult {
  items: MessageSummary[];
  total: number;
  hasMore: boolean;
}

export interface SearchMessagesInput {
  query: string;
  accountId?: string;
  categoryId?: string;
  limit?: number;
}

export interface MessageSearchHit {
  id: string;
  accountId: string;
  threadId: string;
  fromName: string;
  fromEmail: string;
  subject: string;
  snippet: string;
  categoryId: string;
  urgency: string;
  isRead: boolean;
  receivedAt: string;
}

export interface GetMessageDetailInput {
  messageId: string;
}

export interface MessageAttachment {
  id: string;
  filename: string;
  mimeType: string;
  sizeBytes: number;
}

export interface MessageDetail {
  id: string;
  accountId: string;
  threadId: string;
  fromName: string;
  fromEmail: string;
  toEmails: string[];
  ccEmails: string[];
  subject: string;
  categoryId: string;
  urgency: string;
  isRead: boolean;
  isStarred: boolean;
  receivedAt: string;
  bodyText: string;
  sanitizedHtmlUrl: string;
  hasRemoteImages: boolean;
  remoteImageCount: number;
  attachments: MessageAttachment[];
}

export interface MarkMessageReadInput {
  messageId: string;
  isRead: boolean;
}

export interface MarkMessageReadResult {
  updated: boolean;
}

export type DecisionProvider = "layaLocal" | "jevApi" | "disabled";

export type GenerativeProvider =
  | "openai"
  | "anthropic"
  | "openaiCompatible"
  | "ollama"
  | "aiCli";

export type AiCliPreset = "agy" | "pi" | "codex" | "custom";

export type AiSlotKind = "decision" | "generative";

export interface DecisionSlotConfig {
  enabled: boolean;
  provider: DecisionProvider;
  endpoint: string;
  model: string;
  credentialId: string | null;
  confidenceThreshold: number;
}

export interface GenerativeSlotConfig {
  provider: GenerativeProvider;
  endpoint: string;
  model: string;
  credentialId: string | null;
  cliPreset: AiCliPreset | null;
  cliCommand: string | null;
  cliExtraArgs: string[];
}

export interface AiEngineConfig {
  decisionSlot: DecisionSlotConfig;
  generativeSlot: GenerativeSlotConfig;
  globalPreferencePrompt: string;
  otpBypassSilent: boolean;
}

export type SaveAiConfigInput = AiEngineConfig;

export interface ProbeAiSlotInput {
  slot: AiSlotKind;
  modelOverride?: string | null;
}

export interface AiProbeResult {
  ok: boolean;
  slot: AiSlotKind;
  provider: string;
  model: string;
  latencyMs: number;
  message: string;
  availableModels: string[];
}

export type HardRuleMatchType = "sender" | "domain" | "listId" | "subjectKeyword";

export type HardRuleSource =
  | "userMark"
  | "dailyDistill"
  | "weeklyDistill"
  | "monthlyDistill"
  | "mcpClient";

export interface HardRuleSummary {
  id: string;
  matchType: HardRuleMatchType;
  matchValue: string;
  targetCategoryId: string;
  targetUrgency: UrgencyLevel | null;
  source: HardRuleSource;
  hitCount: number;
  enabled: boolean;
  createdAt: string;
}

export interface CorrectionMemorySummary {
  id: string;
  senderDomain: string;
  subjectPattern: string;
  originalCategoryId: string | null;
  correctedCategoryId: string;
  correctedUrgency: UrgencyLevel | null;
  userNote: string | null;
  createdAt: string;
}

export interface RuleListResponse {
  hardRules: HardRuleSummary[];
  correctionMemories: CorrectionMemorySummary[];
}

export type TriageMarkScope =
  | "singleMessage"
  | "senderRule"
  | "domainRule"
  | "semanticMemory";

export interface MarkMessageTriageInput {
  messageId: string;
  categoryId: string;
  urgency?: UrgencyLevel | null;
  scope: TriageMarkScope;
  userNote?: string | null;
}

export interface TriageMarkResult {
  messageId: string;
  categoryId: string;
  urgency: UrgencyLevel | null;
  scope: TriageMarkScope;
  createdRuleId: string | null;
  createdMemoryId: string | null;
  multiPurposeSenderWarning: string | null;
}

export interface DeleteRuleInput {
  ruleId: string;
}

export interface DeleteRuleResult {
  deleted: boolean;
}

export interface NotificationPolicy {
  digestIntervalMinutes: number;
  digestFixedTimes: string[];
  quietHoursEnabled: boolean;
  quietHoursStart: string;
  quietHoursEnd: string;
  otpBypassQuietHours: boolean;
  otpBypassSilent: boolean;
}

export type SaveNotificationPolicyInput = NotificationPolicy;

export const TUULIK_COMMANDS = {
  getDaemonStatus: "get_daemon_status",
  listAccounts: "list_accounts",
  listCategories: "list_categories",
  listPendingApprovals: "list_pending_approvals",
  getAiRoutingStatus: "get_ai_routing_status",
  listCredentials: "list_credentials",
  saveCredential: "save_credential",
  deleteCredential: "delete_credential",
  detectMailProvider: "detect_mail_provider",
  createAccount: "create_account",
  triggerAccountSync: "trigger_account_sync",
  listMessages: "list_messages",
  searchMessages: "search_messages",
  getMessageDetail: "get_message_detail",
  markMessageRead: "mark_message_read",
  getAiConfig: "get_ai_config",
  saveAiConfig: "save_ai_config",
  probeAiSlot: "probe_ai_slot",
  listRules: "list_rules",
  markMessageTriage: "mark_message_triage",
  deleteRule: "delete_rule",
  getNotificationPolicy: "get_notification_policy",
  saveNotificationPolicy: "save_notification_policy",
} as const;

export type TuulikCommandName = (typeof TUULIK_COMMANDS)[keyof typeof TUULIK_COMMANDS];

export type TransportMode = "tauri" | "browser-mock";

export interface TuulikTransport {
  readonly mode: TransportMode;
  getDaemonStatus(): Promise<DaemonStatus>;
  listAccounts(): Promise<AccountSummary[]>;
  listCategories(): Promise<CategorySummary[]>;
  listPendingApprovals(): Promise<ApprovalProposalSummary[]>;
  getAiRoutingStatus(): Promise<AiRoutingStatus>;
  listCredentials(): Promise<CredentialSummary[]>;
  saveCredential(input: SaveCredentialInput): Promise<CredentialSummary>;
  deleteCredential(input: DeleteCredentialInput): Promise<DeleteCredentialResult>;
  detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection>;
  createAccount(input: CreateAccountInput): Promise<AccountSummary>;
  triggerAccountSync(input?: TriggerAccountSyncInput): Promise<TriggerAccountSyncResult>;
  listMessages(input?: ListMessagesInput): Promise<ListMessagesResult>;
  searchMessages(input: SearchMessagesInput): Promise<MessageSearchHit[]>;
  getMessageDetail(input: GetMessageDetailInput): Promise<MessageDetail>;
  markMessageRead(input: MarkMessageReadInput): Promise<MarkMessageReadResult>;
  getAiConfig(): Promise<AiEngineConfig>;
  saveAiConfig(input: SaveAiConfigInput): Promise<AiEngineConfig>;
  probeAiSlot(input: ProbeAiSlotInput): Promise<AiProbeResult>;
  listRules(): Promise<RuleListResponse>;
  markMessageTriage(input: MarkMessageTriageInput): Promise<TriageMarkResult>;
  deleteRule(input: DeleteRuleInput): Promise<DeleteRuleResult>;
  getNotificationPolicy(): Promise<NotificationPolicy>;
  saveNotificationPolicy(input: SaveNotificationPolicyInput): Promise<NotificationPolicy>;
}
