export type AccountSyncStatus = "idle" | "syncing" | "error" | "authExpired";

export type UrgencyLevel = "instant" | "digest" | "silent";

export type ApprovalProposalKind =
  | "expungeMessages"
  | "bulkCrossCategoryDelete"
  | "highRiskUnsubscribe"
  | "highRiskRuleChange"
  | "updateCategory"
  | "deleteCategory"
  | "sendEmail";

type ApprovalProposalSource =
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
  authMode?: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
}

export interface CategorySummary {
  id: string;
  name: string;
  descriptionPrompt?: string;
  defaultUrgency: UrgencyLevel;
  defaultMerge?: boolean;
  colorToken: string;
  isBuiltin?: boolean;
  sortOrder?: number;
  unreadCount: number;
  totalCount: number;
}

export interface CreateCategoryInput {
  id?: string | null;
  name: string;
  descriptionPrompt: string;
  defaultUrgency: UrgencyLevel;
  defaultMerge?: boolean | null;
  colorToken?: string | null;
  sortOrder?: number | null;
}

export interface UpdateCategoryInput {
  categoryId: string;
  name?: string | null;
  descriptionPrompt?: string | null;
  defaultUrgency?: UrgencyLevel | null;
  defaultMerge?: boolean | null;
  colorToken?: string | null;
  sortOrder?: number | null;
}

export interface DeleteCategoryInput {
  categoryId: string;
  fallbackCategoryId?: string | null;
}

export interface DeleteCategoryResult {
  deleted: boolean;
  categoryId: string;
  fallbackCategoryId: string;
  reassignedMessageCount: number;
}

export interface ApprovalProposalSummary {
  id: string;
  kind: ApprovalProposalKind | (string & {});
  title: string;
  affectedCount: number;
  source: ApprovalProposalSource;
  createdAt: string;
  scheduledWindow: string | null;
  payloadPreview?: import("@/lib/utils").DataRecord | null;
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
  promptTokens30d?: number;
  completionTokens30d?: number;
  totalTokens30d?: number;
}

export type CredentialKind = "mailPassword" | "mailOauthToken" | "aiApiKey" | "custom";

export interface CredentialSummary {
  id: string;
  label: string;
  kind: CredentialKind;
  accountOrProvider: string;
  updatedAt: string;
  configured: boolean;
  maskedPreview?: string | null;
}

export interface CopyCredentialSecretInput {
  id: string;
}

export interface CopyCredentialSecretResult {
  copied: boolean;
  maskedPreview?: string | null;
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
  providerId?: string;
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
  supportedAuthModes: AccountAuthMode[];
  oauthSupported: boolean;
  authHelpUrl: string | null;
  oauthHelpUrl?: string | null;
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

export type SyncFolderRole = MessageFolderRole;

export interface TriggerAccountSyncInput {
  accountId?: string;
  folderRole?: SyncFolderRole;
  fetchOlder?: boolean;
}

export interface AccountSyncError {
  accountId: string;
  message: string;
}

export interface TriggerAccountSyncResult {
  syncedAccounts: number;
  fetchedMessages: number;
  errors: AccountSyncError[];
  acceptedAccounts?: string[];
  inProgressAccounts?: string[];
}

export interface ResetMessageCacheInput {
  accountId?: string;
}

export interface ResetMessageCacheResult {
  clearedCheckpoints: number;
  sync: TriggerAccountSyncResult;
}

export interface FolderSyncState {
  accountId: string;
  folderRole: SyncFolderRole;
  initialSyncCompleted: boolean;
  hasMoreRemote: boolean;
  backfillOldestUid: number | null;
}

export interface ListFolderSyncStatesInput {
  accountId?: string;
}

export interface ListFolderSyncStatesResult {
  states: FolderSyncState[];
}

export interface CopyMessageOtpInput {
  messageId: string;
}

export interface CopyMessageOtpResult {
  copied: boolean;
  nativeNoticeSent: boolean;
  fallbackToastRequired: boolean;
}

export type FolderFilterRole = "inbox" | "starred" | "archive" | "trash" | "spam" | "all";

export type MessageFolderRole = "inbox" | "archive" | "trash" | "spam" | "sent" | "drafts";

export interface ListMessagesInput {
  accountId?: string;
  categoryId?: string;
  folderRole?: FolderFilterRole | null;
  unreadOnly?: boolean;
  limit?: number;
  offset?: number;
  cursor?: string | null;
  groupByThread?: boolean;
}

export interface MessageSummary {
  id: string;
  accountId: string;
  threadId: string;
  fromName: string | null;
  fromEmail: string;
  subject: string;
  snippet: string;
  categoryId: string;
  urgency: string;
  folderRole: MessageFolderRole;
  isRead: boolean;
  isStarred: boolean;
  hasAttachments: boolean;
  receivedAt: string;
  threadCount?: number;
  threadUnreadCount?: number;
  threadHasStarred?: boolean;
  threadHasAttachments?: boolean;
  threadParticipants?: string[];
  subjectFingerprint?: string;
  hasOtp?: boolean;
  mergeEligible?: boolean;
}

export interface ListMessagesResult {
  items: MessageSummary[];
  total: number;
  hasMore: boolean;
  nextCursor?: string | null;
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
  fromName: string | null;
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

interface MessageAttachment {
  id: string;
  filename: string;
  mimeType: string;
  sizeBytes: number;
}

export interface MessageDetail {
  id: string;
  accountId: string;
  threadId: string;
  fromName: string | null;
  fromEmail: string;
  toEmails: string[];
  ccEmails: string[];
  subject: string;
  categoryId: string;
  urgency: string;
  folderRole: MessageFolderRole;
  isRead: boolean;
  isStarred: boolean;
  receivedAt: string;
  bodyText: string;
  sanitizedHtmlUrl: string;
  hasRemoteImages: boolean;
  remoteImageCount: number;
  attachments: MessageAttachment[];
  hasOtp?: boolean;
  bodyTruncated?: boolean;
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
  | "localLlm"
  | "aiCli";

export type AiCliPreset = string;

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

type AiAuthStatus = "authenticated" | "unauthenticated" | "unknown";

export interface LaunchAiCliLoginInput {
  specId: string;
  commandOverride?: string | null;
  authMethodId?: string | null;
}

export interface LaunchAiCliLoginResult {
  ok: boolean;
  authenticated: boolean;
  launchedTerminal: boolean;
  loginCommand?: string | null;
  message: string;
}

export interface AiProbeResult {
  ok: boolean;
  slot: AiSlotKind;
  provider: string;
  model: string;
  latencyMs: number;
  message: string;
  availableModels: string[];
  authStatus?: AiAuthStatus | null;
  authMethods?: AcpAuthMethod[];
  loginCommand?: string | null;
}

export type AcpAgentPreset = string;

export type AcpPermissionPolicy = "denyAll" | "allowReadOnly" | "allowAll";

export interface AcpConfig {
  enabled: boolean;
  agentPreset: AcpAgentPreset;
  command: string;
  args: string[];
  workingDir: string | null;
  model?: string | null;
  permissionPolicy?: AcpPermissionPolicy;
  systemPrompt: string;
  forwardAnalyzedNotifications: boolean;
  forwardEveryMessageUpdate: boolean;
  allowVerificationCodes: boolean;
}

export type SaveAcpConfigInput = AcpConfig;

export interface ProbeAcpConnectionInput {
  config?: AcpConfig | null;
}

interface AcpAuthMethod {
  id: string;
  name: string;
  description?: string | null;
}

export interface ProbeAcpConnectionResult {
  ok: boolean;
  agentName: string | null;
  agentVersion: string | null;
  protocolVersion: string | null;
  latencyMs: number;
  message: string;
  authenticated: boolean;
  authMethods: AcpAuthMethod[];
  resolvedCommand?: string | null;
  loginCommand?: string | null;
}

export interface AiModelOption {
  id: string;
  label: string;
  provider?: string | null;
}

export interface ListAiModelsInput {
  slot: AiSlotKind;
  provider: string;
  endpoint: string;
  credentialId?: string | null;
  apiKey?: string | null;
  cliPreset?: AiCliPreset | null;
  cliCommand?: string | null;
}

export interface ListAiModelsResult {
  models: string[];
  latencyMs: number;
  modelItems?: AiModelOption[];
  note?: string | null;
}

export interface AuthenticateAcpInput {
  methodId: string;
  config?: AcpConfig | null;
}

export interface AuthenticateAcpResult {
  ok: boolean;
  authenticated: boolean;
  methodId: string;
  message: string;
}

type LocalToolInstallStatus = "installed" | "needsAdapter" | "notFound";

export interface DetectedLocalTool {
  specId: string;
  displayName: string;
  status: LocalToolInstallStatus;
  path?: string | null;
  version?: string | null;
  adapterHint?: string | null;
  defaultCommand?: string | null;
  isDomestic?: boolean;
}

export interface DetectLocalAiToolsResult {
  cliTools: DetectedLocalTool[];
  acpAgents: DetectedLocalTool[];
}

export interface ListAcpModelsInput {
  config?: AcpConfig | null;
}

export interface SendAcpTestEventInput {
  config?: AcpConfig | null;
  samplePrompt?: string | null;
}

export interface SendAcpTestEventResult {
  ok: boolean;
  outputText: string;
  latencyMs: number;
  message: string;
}

export interface OpenOsNotificationSettingsResult {
  opened: boolean;
}

type HardRuleMatchType = "sender" | "domain" | "listId" | "subjectKeyword";

type HardRuleSource =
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

export type TriageMarkScope = "singleMessage" | "senderRule" | "domainRule" | "semanticMemory";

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

export type DigestDeliveryMode = "nativeThreadStack" | "singleSummaryCard";

type NotificationActionIntent =
  | "openMessage"
  | "openQuickReply"
  | "openDigestBatch"
  | "retryFailedReply"
  | "reauthorizeAccount";

export interface NotificationPolicy {
  digestIntervalMinutes: number;
  digestFixedTimes: string[];
  quietHoursEnabled: boolean;
  quietHoursStart: string;
  quietHoursEnd: string;
  otpBypassQuietHours: boolean;
  otpBypassSilent: boolean;
  digestDeliveryMode: DigestDeliveryMode;
}

export type SaveNotificationPolicyInput = Omit<NotificationPolicy, "digestDeliveryMode"> & {
  digestDeliveryMode?: DigestDeliveryMode;
};

export interface SendQuickReplyInput {
  parentMessageId: string;
  bodyText: string;
  idempotencyKey?: string | null;
}

export interface SendQuickReplyResult {
  replyId: string;
  status: string;
  recipientEmail: string;
  sentMessageId: string | null;
  rfcMessageId: string | null;
  errorMessage: string | null;
}

export interface ListDigestBatchInput {
  batchId: string;
}

export interface DigestBatchMessageDto {
  id: string;
  messageId: string;
  accountId: string;
  categoryId: string;
  categoryName: string;
  fromEmail: string;
  subject: string;
  aiSummary: string | null;
  enqueuedAt: number;
  replyCapable: boolean;
}

export interface ListDigestBatchResponseDto {
  batchId: string;
  items: DigestBatchMessageDto[];
}

export interface GetOutboundReplyInput {
  replyId: string;
}

export interface FailedReplyDraftDto {
  replyId: string;
  accountId: string;
  parentMessageId: string;
  recipientEmail: string;
  subject: string;
  bodyText: string;
  status: string;
  errorMessage: string | null;
  createdAt: number;
}

export type MessageBehaviorAction = "opened" | "archived" | "trashed" | "deleted" | "ignored";

export interface RecordMessageBehaviorInput {
  messageId: string;
  action: MessageBehaviorAction;
}

export interface RecordMessageBehaviorResult {
  recorded: boolean;
}

export interface GetAnalysisStatsInput {
  windowDays?: number | null;
}

export interface AnalysisStats {
  windowDays: number;
  totalAnalyzed: number;
  l0RuleHits: number;
  l1DecisionCalls: number;
  l2LlmCalls: number;
  userMarks: number;
  correctedCount: number;
  /**
   * Normalized ratio in `[0, 1]` representing L0 rule hit rate.
   */
  l0HitRate: number;
  estimatedTokensSaved: number;
  totalPromptTokens: number;
  totalCompletionTokens: number;
  avgLatencyMs: number;
}

export type DistillationTier = "daily" | "weekly" | "monthly";

export type DistillationRunStatus = "running" | "completed" | "failed";

export interface DistillationRunSummary {
  id: string;
  tier: DistillationTier;
  status: DistillationRunStatus;
  recordsAnalyzed: number;
  rulesCreated: number;
  rulesDisabled: number;
  proposalsQueued: number;
  rollbackAvailable: boolean;
  rolledBackAt: string | null;
  summary: string;
  createdAt: string;
}

export interface UserProfilePrompt {
  id: string;
  version: number;
  promptText: string;
  tokenCount: number;
  sourceRunId: string | null;
  createdAt: string;
}

export interface ListDistillationRunsInput {
  limit?: number | null;
}

export interface ListDistillationRunsResult {
  runs: DistillationRunSummary[];
  activeProfile: UserProfilePrompt | null;
}

export interface RunDistillationInput {
  tier: DistillationTier;
  locale?: string | null;
}

export interface RollbackDistillationRunInput {
  runId: string;
}

export interface RollbackDistillationRunResult {
  rolledBack: boolean;
  restoredRulesCount: number;
  restoredProfileVersion: number | null;
}

export interface UpdateUserProfilePromptInput {
  promptText: string;
}

export interface UpdateUserProfilePromptResult {
  activeProfile: UserProfilePrompt | null;
}

export type CleanupScope = "trash" | "category" | "selectedMessages";

export type CleanupAction = "archive" | "trash" | "expunge";

export interface PlanCleanupInput {
  scope: CleanupScope;
  accountId?: string | null;
  categoryId?: string | null;
  messageIds?: string[] | null;
  olderThanDays?: number | null;
  senderEmail?: string | null;
  unreadOnly?: boolean | null;
  readOnly?: boolean | null;
  action: CleanupAction;
}

export interface CleanupSenderBucket {
  senderEmail: string;
  count: number;
}

export interface CleanupPlan {
  planId: string;
  action: CleanupAction;
  candidateCount: number;
  eligibleCount: number;
  excludedStarredCount: number;
  excludedWhitelistCount: number;
  eligibleMessageIds: string[];
  topSenders: CleanupSenderBucket[];
  requiresApprovalQueue: boolean;
  warning: string | null;
}

export interface ExecuteCleanupInput {
  action: CleanupAction;
  messageIds: string[];
  reason?: string | null;
  urgentInteractive?: boolean | null;
}

type CleanupExecutionStatus = "completed" | "queuedForReview" | "partial";

export interface CleanupExecutionError {
  messageId: string;
  message: string;
}

export interface CleanupExecutionResult {
  status: CleanupExecutionStatus;
  affectedCount: number;
  queuedProposalId: string | null;
  scheduledWindow: string | null;
  auditId: string;
  errors: CleanupExecutionError[];
}

export interface ApprovalBatchDecision {
  proposalId: string;
  approved: boolean;
  reviewerNote?: string | null;
}

export interface ResolveApprovalBatchInput {
  decisions: ApprovalBatchDecision[];
}

export type ApprovalResolutionStatus = "approved" | "rejected" | "executed" | "failed";

export interface ApprovalResolutionItem {
  proposalId: string;
  status: ApprovalResolutionStatus;
  osAuthVerified: boolean;
  message: string | null;
}

export interface ResolveApprovalBatchResult {
  results: ApprovalResolutionItem[];
}

type UnsubscribeStatus = "unsubscribed" | "mailtoRequired" | "unsupported" | "failed";

type UnsubscribeMethod = "rfc8058OneClick" | "mailto" | "none";

export interface UnsubscribeSenderInput {
  messageId: string;
}

export interface UnsubscribeSenderResult {
  status: UnsubscribeStatus;
  method: UnsubscribeMethod;
  target: string | null;
  message: string;
}

export interface GetFolderCountsInput {
  accountId?: string;
}

export interface AccountFolderCounts {
  inboxUnread: number;
  inboxTotal: number;
  starredUnread?: number;
  starredTotal: number;
  archiveUnread?: number;
  archiveTotal: number;
  spamUnread?: number;
  spamTotal: number;
  trashUnread?: number;
  trashTotal: number;
}

export interface FolderCounts {
  inboxUnread: number;
  inboxTotal: number;
  starredUnread?: number;
  starredTotal: number;
  archiveUnread?: number;
  archiveTotal: number;
  spamUnread?: number;
  spamTotal: number;
  trashUnread?: number;
  trashTotal: number;
  byAccount?: Record<string, AccountFolderCounts>;
}

export interface SetMessageStarredInput {
  messageIds: string[];
  isStarred: boolean;
}

export interface SetMessageStarredResult {
  updatedCount: number;
}

type BatchMessageMutationStatus = "completed" | "partial";

export interface BatchMessageMutationError {
  messageId: string;
  message: string;
}

export interface BatchMessageMutationResult {
  status: BatchMessageMutationStatus;
  affectedCount: number;
  auditId: string;
  errors: BatchMessageMutationError[];
}

export interface RestoreMessagesInput {
  messageIds: string[];
  targetFolder?: MessageFolderRole | null;
}

export interface ReportSpamInput {
  messageIds: string[];
}

export interface MarkNotSpamInput {
  messageIds: string[];
}

export interface TestAccountConnectionInput {
  email: string;
  providerId?: string;
  authMode: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
  secret: string;
}

export interface TestAccountConnectionResult {
  ok: boolean;
  imapLatencyMs: number | null;
  detectedCapabilities: string[];
  message: string;
}

type OAuthLoginStatus = "authorized" | "clientIdRequired" | "cancelled" | "failed";

export interface StartOAuthLoginInput {
  providerId: string;
  accountId?: string;
  emailHint?: string;
  clientIdOverride?: string;
  clientSecretOverride?: string;
  sessionId?: string;
  openBrowser?: boolean;
}

export interface CancelOAuthLoginInput {
  sessionId: string;
}

export interface CancelOAuthLoginResult {
  cancelled: boolean;
}

export type BatchTriageScope = "unclassified" | "unread" | "all";

export interface TriageAllMessagesInput {
  accountId?: string;
  scope?: BatchTriageScope;
  includeAlreadyTriaged?: boolean;
  limit?: number;
}

export interface BatchTriageStatus {
  running: boolean;
  jobId: string | null;
  scope: BatchTriageScope | null;
  processed: number;
  total: number;
  succeeded: number;
  failed: number;
}

export interface TriageAllMessagesResult {
  started: boolean;
  jobId: string | null;
  total: number;
  aiConfigured: boolean;
  message: string;
}

export interface CancelBatchTriageResult {
  cancelled: boolean;
}

export type LayaModelVariant = "int8" | "fp32";

export type LayaMirrorSource = "huggingFace" | "hfMirror";

export interface LayaRuntimeStatus {
  installed: boolean;
  running: boolean;
  downloading: boolean;
  variant: LayaModelVariant | null;
  endpoint: string;
  modelName: string;
  diskBytes: number;
  ortReady: boolean;
  lastError: string | null;
  progressStage?: string | null;
  progressPercent?: number | null;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
}

export interface DownloadLayaModelInput {
  variant?: LayaModelVariant;
  mirror?: LayaMirrorSource;
}

export interface DownloadLayaModelResult {
  started: boolean;
  message: string;
}

export interface CancelLayaDownloadResult {
  cancelled: boolean;
}

export interface DeleteLayaModelResult {
  deleted: boolean;
}

export type LocalLlmTier = "lite" | "balanced" | "pro";

export type LocalLlmMirrorSource = "modelScope" | "hfMirror" | "huggingFace";

export interface LocalLlmRuntimeStatus {
  installed: boolean;
  running: boolean;
  downloading: boolean;
  activeTier: LocalLlmTier | null;
  installedTiers: LocalLlmTier[];
  downloadingTier: LocalLlmTier | null;
  endpoint: string;
  modelName: string;
  diskBytes: number;
  runtimeReady: boolean;
  lastError: string | null;
  progressStage?: string | null;
  progressPercent?: number | null;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
}

export interface DownloadLocalLlmInput {
  tier?: LocalLlmTier;
  mirror?: LocalLlmMirrorSource;
}

export interface DownloadLocalLlmResult {
  started: boolean;
  message: string;
}

export interface CancelLocalLlmDownloadResult {
  cancelled: boolean;
}

export interface DeleteLocalLlmInput {
  tier?: LocalLlmTier | null;
}

export interface DeleteLocalLlmResult {
  deleted: boolean;
}

export type McpIntegrationMode = "plugin" | "mcpAndSkill" | "mcpConfig";

export interface McpIntegrationItem {
  id: string;
  name: string;
  mode: McpIntegrationMode;
  detected: boolean;
  installed: boolean;
  configPath: string;
  pluginPath: string | null;
  commandPreview: string;
}

export type McpToolTier = "l1ReadOnly" | "l2ReversibleWrite" | "l3HighRiskApproval";

export interface McpToolInfo {
  name: string;
  tier: McpToolTier;
  description: string;
}

export interface McpIntegrationsList {
  cliInstalled: boolean;
  cliCommandName: string;
  platform: string;
  items: McpIntegrationItem[];
  tools: McpToolInfo[];
}

export interface ReauthorizeAccountInput {
  accountId: string;
  authMode?: AccountAuthMode;
  secret: string;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
}

export interface UpdateAccountInput {
  accountId: string;
  displayName?: string;
  authMode?: AccountAuthMode;
  imapHost?: string;
  imapPort?: number;
  smtpHost?: string;
  smtpPort?: number;
  secret?: string;
}

export interface ComposeAttachment {
  id: string;
  filename: string;
  mimeType: string;
  sizeBytes: number;
  dataBase64: string;
}

export interface ComposeDraft {
  id: string;
  accountId: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  bodyHtml: string;
  bodyText: string;
  attachments: ComposeAttachment[];
  updatedAt: string;
  createdAt: string;
}

export interface SaveComposeDraftInput {
  id?: string | null;
  accountId: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  bodyHtml: string;
  bodyText: string;
  attachments: ComposeAttachment[];
}

export interface DeleteComposeDraftInput {
  draftId: string;
}

export interface DeleteComposeDraftResult {
  deleted: boolean;
}

export interface SendMailInput {
  accountId: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  bodyHtml: string;
  bodyText: string;
  attachments: ComposeAttachment[];
  draftId?: string | null;
}

export interface SendMailResult {
  sent: boolean;
  rfcMessageId: string;
  smtpResponse: string;
  deletedDraftId: string | null;
}

export interface DownloadMessageAttachmentInput {
  messageId: string;
  attachmentId: string;
}

export interface DownloadMessageAttachmentResult {
  filename: string;
  mimeType: string;
  sizeBytes: number;
  dataBase64: string;
  savedPath: string | null;
}

export interface StartOAuthLoginResult {
  status: OAuthLoginStatus;
  email: string | null;
  accessTokenExpiresAt: string | null;
  tokenPayloadJson: string | null;
  message: string;
}

type AppUpdateChannel = "stable" | "beta";

type AppInstallKind =
  | "mac_app_bundle"
  | "windows_inno"
  | "windows_msi"
  | "windows_portable"
  | "linux_appimage"
  | "linux_tarball"
  | "linux_system_package"
  | "cli_standalone"
  | "development";

export interface UpdateSettingsDto {
  autoCheck: boolean;
  includeBeta: boolean;
  skippedVersion: string | null;
  lastCheckedAtSecs: number | null;
  clientId: string;
}

export interface SaveUpdateSettingsInput {
  autoCheck?: boolean;
  includeBeta?: boolean;
  skippedVersion?: string | null;
  clearSkippedVersion?: boolean;
}

export interface CheckForUpdatesInput {
  includeBeta?: boolean;
  lang?: string;
}

interface AppUpdateAssetDto {
  filename: string;
  size: number;
  sha256: string;
}

export interface AppUpdateCheckDto {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  channel: AppUpdateChannel;
  resolvedChannel: AppUpdateChannel;
  isPrerelease: boolean;
  installKind: AppInstallKind;
  canSelfUpdate: boolean;
  usedFallback: boolean;
  upgradeCommand: string;
  releaseUrl: string | null;
  publishedAt: string | null;
  notes: string;
  asset: AppUpdateAssetDto | null;
  skippedByUser: boolean;
}

type AppUpdateProgressPhase = "downloading" | "verifying" | "ready" | "cancelled" | "failed";

export interface AppUpdateProgressEventDto {
  phase: AppUpdateProgressPhase;
  version: string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  message: string | null;
}

export interface DownloadAppUpdateResultDto {
  version: string;
  filePath: string;
  size: number;
}

export interface AppUpdateApplyDto {
  kind: "restartRequired" | "installerLaunched" | "manualActionRequired";
  message: string | null;
  spawnedRelaunch: boolean;
  command: string | null;
  url: string | null;
}

export interface PendingUpdateWakeDto {
  availableUpdate: AppUpdateCheckDto | null;
  openDialog: boolean;
  downloadedVersion: string | null;
}

export interface DeleteAccountInput {
  accountId: string;
}

export interface DeleteAccountResult {
  deleted: boolean;
}

export interface AutostartStatus {
  enabled: boolean;
  supported: boolean;
  platform: string;
  method: string;
  target: string;
  requiresApproval: boolean;
}

export interface SetAutostartEnabledInput {
  enabled: boolean;
}

export interface CliInstallStatus {
  installed: boolean;
  inPath: boolean;
  supported: boolean;
  platform: string;
  channel: "dev" | "beta" | "stable" | (string & {});
  commandName: string;
  installPath: string | null;
  targetPath: string;
  shadowedBy: string | null;
  unavailableReason: string | null;
}

export type FolderSyncPhase = "started" | "completed" | "failed";

type ApprovalReviewTrigger =
  | "scheduledWindow"
  | "thresholdReached"
  | "urgentInteractive"
  | "manualWake";

export interface ApprovalReviewWakePayload {
  trigger: ApprovalReviewTrigger;
  proposalIds: string[];
  pendingCount: number;
  urgent: boolean;
}

export interface ApprovalPolicy {
  reviewWindows: string[];
  batchThreshold: number;
  allowUrgentInteractive: boolean;
  urgentCooldownSecs: number;
  thresholdCooldownSecs: number;
  proposalTtlSecs: number;
  lastUrgentPromptEpoch: number | null;
  lastTriggeredWindowKey: string | null;
  lastThresholdPromptEpoch: number | null;
  updatedAt: number;
}

export interface SaveApprovalPolicyInput {
  reviewWindows: string[];
  batchThreshold: number;
  allowUrgentInteractive: boolean;
  urgentCooldownSecs: number;
  thresholdCooldownSecs: number;
  proposalTtlSecs: number;
}

export interface AuditLogSummary {
  id: string;
  actor: string;
  action: string;
  affectedCount: number;
  osAuthVerified: boolean;
  detailJson: string;
  undoToken: string | null;
  undoneAt: string | null;
  createdAt: string;
  canUndo: boolean;
}

export interface ListAuditLogsInput {
  actor?: string;
  action?: string;
  undoableOnly?: boolean;
  limit?: number;
}

export interface ListAuditLogsResult {
  items: AuditLogSummary[];
}

type UndoAuditStatus = "undone" | "cancelledPending";

export interface UndoAuditActionInput {
  undoToken: string;
}

export interface UndoAuditActionResult {
  status: UndoAuditStatus;
  auditId: string;
  restoredCount: number;
  cancelledPendingMutationIds: string[];
  queuedRestoreMutationIds: string[];
  message: string;
}

export type DaemonEventPayload =
  | {
      event: "mailArrived";
      accountId: string;
      folder: string;
      newCount: number;
      expungedCount: number;
      uidValidityReset: boolean;
      syncedAtEpoch: number;
    }
  | {
      event: "accountStateChanged";
      accountId: string;
      email: string;
      state: string;
      syncStatus: AccountSyncStatus;
      lastSyncAt: string | null;
      lastError: string | null;
    }
  | {
      event: "authExpired";
      accountId: string;
      email: string;
      providerId?: string;
      reason: string;
    }
  | {
      event: "resyncRequired";
      lagged: number;
    }
  | {
      event: "quickReplyResult";
      replyId: string;
      messageId: string;
      accountId: string;
      recipientEmail: string;
      status: string;
      errorMessage: string | null;
    }
  | {
      event: "notificationToast";
      kind: string;
      title: string;
      description: string;
    }
  | {
      event: "folderSyncStateChanged";
      accountId: string;
      folderRole: string;
      phase: FolderSyncPhase;
      error: string | null;
    }
  | {
      event: "approvalReviewRequested";
      trigger: ApprovalReviewTrigger;
      proposalIds: string[];
      pendingCount: number;
      urgent: boolean;
    }
  | {
      event: "oauthUrlReady";
      sessionId: string;
      providerId: string;
      authUrl: string;
    }
  | {
      event: "batchTriageProgress";
      jobId: string;
      processed: number;
      total: number;
      succeeded: number;
      failed: number;
      done: boolean;
      cancelled: boolean;
      error: string | null;
    }
  | {
      event: "layaDownloadProgress";
      stage: string;
      downloadedBytes: number;
      totalBytes: number | null;
      percent: number;
      done: boolean;
      error: string | null;
    }
  | {
      event: "localLlmDownloadProgress";
      tier: string;
      stage: string;
      downloadedBytes: number;
      totalBytes: number | null;
      percent: number;
      done: boolean;
      error: string | null;
    };

type NotificationTargetKind = "message" | "digest" | "account";

export interface NotificationTarget {
  kind: NotificationTargetKind;
  accountId: string | null;
  folderRole: string | null;
  categoryId: string | null;
  messageId: string | null;
  actionIntent?: NotificationActionIntent | null;
  digestBatchId?: string | null;
  failedReplyId?: string | null;
}

export interface NotificationNavigationEvent {
  notificationId: string;
  target: NotificationTarget;
}

export type OsNotificationPermissionStatus = "granted" | "denied" | "notDetermined" | "unsupported";

export const TUULIK_COMMANDS = {
  getDaemonStatus: "get_daemon_status",
  listAccounts: "list_accounts",
  listCategories: "list_categories",
  createCategory: "create_category",
  updateCategory: "update_category",
  deleteCategory: "delete_category",
  listPendingApprovals: "list_pending_approvals",
  getAiRoutingStatus: "get_ai_routing_status",
  listCredentials: "list_credentials",
  saveCredential: "save_credential",
  deleteCredential: "delete_credential",
  copyCredentialSecret: "copy_credential_secret",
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
  listAiModels: "list_ai_models",
  triageAllMessages: "triage_all_messages",
  getBatchTriageStatus: "get_batch_triage_status",
  cancelBatchTriage: "cancel_batch_triage",
  getLayaRuntimeStatus: "get_laya_runtime_status",
  downloadLayaModel: "download_laya_model",
  cancelLayaDownload: "cancel_laya_download",
  deleteLayaModel: "delete_laya_model",
  getLocalLlmRuntimeStatus: "get_local_llm_runtime_status",
  downloadLocalLlm: "download_local_llm",
  cancelLocalLlmDownload: "cancel_local_llm_download",
  deleteLocalLlm: "delete_local_llm",
  getAcpConfig: "get_acp_config",
  saveAcpConfig: "save_acp_config",
  probeAcpConnection: "probe_acp_connection",
  authenticateAcpAgent: "authenticate_acp_agent",
  launchAiCliLogin: "launch_ai_cli_login",
  detectLocalAiTools: "detect_local_ai_tools",
  listAcpModels: "list_acp_models",
  sendAcpTestEvent: "send_acp_test_event",
  listRules: "list_rules",
  markMessageTriage: "mark_message_triage",
  deleteRule: "delete_rule",
  getNotificationPolicy: "get_notification_policy",
  saveNotificationPolicy: "save_notification_policy",
  recordMessageBehavior: "record_message_behavior",
  getAnalysisStats: "get_analysis_stats",
  listDistillationRuns: "list_distillation_runs",
  runDistillation: "run_distillation",
  rollbackDistillationRun: "rollback_distillation_run",
  updateUserProfilePrompt: "update_user_profile_prompt",
  planCleanup: "plan_cleanup",
  executeCleanup: "execute_cleanup",
  resolveApprovalBatch: "resolve_approval_batch",
  unsubscribeSender: "unsubscribe_sender",
  getFolderCounts: "get_folder_counts",
  setMessageStarred: "set_message_starred",
  restoreMessages: "restore_messages",
  reportSpam: "report_spam",
  markNotSpam: "mark_not_spam",
  testAccountConnection: "test_account_connection",
  startOAuthLogin: "start_oauth_login",
  cancelOAuthLogin: "cancel_oauth_login",
  reauthorizeAccount: "reauthorize_account",
  updateAccount: "update_account",
  deleteAccount: "delete_account",
  getAutostartStatus: "get_autostart_status",
  setAutostartEnabled: "set_autostart_enabled",
  consumePendingNotificationTarget: "consume_pending_notification_target",
  getOsNotificationPermissionStatus: "get_os_notification_permission_status",
  requestOsNotificationPermission: "request_os_notification_permission",
  openOsNotificationSettings: "open_os_notification_settings",
  sendQuickReply: "send_quick_reply",
  listComposeDrafts: "list_compose_drafts",
  saveComposeDraft: "save_compose_draft",
  deleteComposeDraft: "delete_compose_draft",
  sendMail: "send_mail",
  downloadMessageAttachment: "download_message_attachment",
  listDigestBatchMessages: "list_digest_batch_messages",
  getOutboundReply: "get_outbound_reply",
  listFolderSyncStates: "list_folder_sync_states",
  copyMessageOtp: "copy_message_otp",
  getApprovalPolicy: "get_approval_policy",
  saveApprovalPolicy: "save_approval_policy",
  consumePendingApprovalReview: "consume_pending_approval_review",
  openApprovalWindow: "open_approval_window",
  closeApprovalWindow: "close_approval_window",
  focusMessageInMainWindow: "focus_message_in_main_window",
  listAuditLogs: "list_audit_logs",
  undoAuditAction: "undo_audit_action",
  getCliInstallStatus: "get_cli_install_status",
  installCliCommand: "install_cli_command",
  uninstallCliCommand: "uninstall_cli_command",
  listMcpIntegrations: "list_mcp_integrations",
  installMcpIntegration: "install_mcp_integration",
  uninstallMcpIntegration: "uninstall_mcp_integration",
  openExternalUrl: "open_external_url",
  copyExternalUrl: "copy_external_url",
  resetMessageCache: "reset_message_cache",
  getUpdateSettings: "get_update_settings",
  saveUpdateSettings: "save_update_settings",
  checkForUpdates: "check_for_updates",
  downloadAppUpdate: "download_app_update",
  cancelAppUpdateDownload: "cancel_app_update_download",
  applyAppUpdate: "apply_app_update",
  skipUpdateVersion: "skip_update_version",
  consumePendingUpdateEvent: "consume_pending_update_event",
  getThreadMessages: "get_thread_messages",
  translateMessage: "translate_message",
  getMessageTranslation: "get_message_translation",
  listAssistantThreads: "list_assistant_threads",
  getAssistantThread: "get_assistant_thread",
  createAssistantThread: "create_assistant_thread",
  deleteAssistantThread: "delete_assistant_thread",
  revertAssistantMessage: "revert_assistant_message",
  sendAssistantMessage: "send_assistant_message",
  cancelAssistantRun: "cancel_assistant_run",
  executeAssistantA2uiAction: "execute_assistant_a2ui_action",
  recordAssistantRepairLesson: "record_assistant_repair_lesson",
  getPrivacySettings: "get_privacy_settings",
  savePrivacySettings: "save_privacy_settings",
  getMessageOtpDisplay: "get_message_otp_display",
  reportDiagnosticEvent: "report_diagnostic_event",
} as const;

type ThreadMessageDirection = "inbound" | "outbound";

export interface GetThreadMessagesInput {
  messageId?: string | null;
  threadId?: string | null;
  includeTrashedOrSpam?: boolean;
}

export interface ThreadMessageItem {
  id: string;
  accountId: string;
  threadId: string;
  direction: ThreadMessageDirection;
  fromName: string | null;
  fromEmail: string;
  toEmails: string[];
  ccEmails: string[];
  subject: string;
  snippet: string;
  categoryId: string;
  urgency: UrgencyLevel;
  isRead: boolean;
  isStarred: boolean;
  folderRole: string;
  receivedAt: string;
  bodyText: string;
  bodyTextMain: string;
  bodyTextQuoted?: string | null;
  sanitizedHtmlUrl: string;
  hasRemoteImages: boolean;
  remoteImageCount: number;
  attachments: MessageAttachment[];
  hasOtp?: boolean;
  bodyTruncated?: boolean;
}

export interface ThreadMessagesResponse {
  threadId: string;
  subject: string;
  messageCount: number;
  unreadCount: number;
  messages: ThreadMessageItem[];
}

export interface TranslateMessageInput {
  messageId: string;
  targetLang?: string | null;
  force?: boolean;
}

export interface GetMessageTranslationInput {
  messageId: string;
  targetLang: string;
}

export interface MessageTranslation {
  messageId: string;
  targetLang: string;
  translatedSubject: string;
  translatedBodyText: string;
  hasTranslatedHtml: boolean;
  cached: boolean;
  provider: string;
  model: string;
  updatedAt: string;
}

export interface PrivacySettings {
  maskOtpInDisplay: boolean;
  diagnosticsEnabled?: boolean;
}

type DiagnosticEventCode =
  | "a2ui.zod_validation_failed"
  | "a2ui.validation_rejected"
  | "a2ui.action_execution_failed"
  | "ui.react_error_boundary"
  | "ui.unhandled_rejection"
  | "ipc.deserialization_failed"
  | "storage.migration_anomaly"
  | "translation.parse_failed"
  | "diagnostics.smoke_test";

type DiagnosticLevel = "warning" | "error" | "fatal";

export interface ReportDiagnosticEventInput {
  code: DiagnosticEventCode;
  level?: DiagnosticLevel;
  message: string;
  fingerprint?: string;
  tags?: Record<string, string>;
}

export interface ReportDiagnosticEventResult {
  accepted: boolean;
  droppedReason?: string | null;
}

export interface MessageOtpDisplay {
  messageId: string;
  hasOtp: boolean;
  masked: boolean;
  code: string | null;
}

type AssistantMessageRole = "user" | "assistant";

type AssistantTurnStatus = "running" | "completed" | "cancelled" | "error";

type AssistantToolStatus = "running" | "completed" | "error";

export interface A2uiSurfaceActionState {
  actionName: string;
  status: string;
  message: string;
  undoToken?: string | null;
  approvalId?: string | null;
  undone: boolean;
  executedAt?: string;
}

export type AssistantBlock =
  | { type: "thinking"; id: string; text: string; running?: boolean }
  | {
      type: "toolCall";
      toolCallId: string;
      name: string;
      title: string;
      status: AssistantToolStatus;
      summary?: string | null;
      undoToken?: string | null;
    }
  | { type: "text"; id: string; text: string }
  | {
      type: "a2uiSurface";
      surfaceId: string;
      messages: import("@/lib/utils").DataRecord[];
      actionState?: A2uiSurfaceActionState | null;
    };

export interface AssistantContextSnapshot {
  activeFolder?: string | null;
  activeCategoryId?: string | null;
  searchQuery?: string | null;
  messageId?: string | null;
  threadId?: string | null;
  subject?: string | null;
}

export interface AssistantThreadSummary {
  id: string;
  title: string;
  boundMessageId?: string | null;
  boundThreadId?: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface AssistantMessage {
  id: string;
  threadId: string;
  role: AssistantMessageRole;
  contentText: string;
  blocks: AssistantBlock[];
  status: AssistantTurnStatus;
  contextSnapshot?: AssistantContextSnapshot | null;
  errorMessage?: string | null;
  createdAt: string;
}

export interface AssistantThreadDetail {
  thread: AssistantThreadSummary;
  messages: AssistantMessage[];
}

export interface SendAssistantMessageInput {
  threadId?: string | null;
  prompt: string;
  attachCurrentContext: boolean;
  contextSnapshot?: AssistantContextSnapshot | null;
}

export interface SendAssistantMessageResponse {
  runId: string;
  threadId: string;
  userMessageId: string;
  assistantMessageId: string;
}

export interface RevertAssistantMessageInput {
  threadId: string;
  messageId: string;
}

export interface RevertAssistantMessageResult {
  threadId: string;
  revertedCount: number;
  restoredPrompt: string;
  messages: AssistantMessage[];
}

export interface ExecuteAssistantA2uiActionInput {
  assistantMessageId?: string;
  surfaceId: string;
  actionName: string;
  context: import("@/lib/utils").DataRecord;
  confirmedInUi?: boolean;
}

export interface ExecuteAssistantA2uiActionResponse {
  status: string;
  message: string;
  undoToken?: string | null;
  approvalId?: string | null;
  alreadyExecuted?: boolean;
}

export interface RecordAssistantRepairLessonInput {
  kind: string;
  target: string;
  errorCode?: string | null;
  lesson: string;
}

export interface RecordAssistantRepairLessonResponse {
  auditId: string;
  stored: boolean;
}

type AssistantStreamEventKind =
  | { kind: "stageChanged"; stage: string }
  | { kind: "thinkingDelta"; delta: string }
  | { kind: "textDelta"; delta: string }
  | {
      kind: "toolCall";
      toolCallId: string;
      name: string;
      title: string;
      status: AssistantToolStatus;
      summary?: string | null;
      undoToken?: string | null;
    }
  | {
      kind: "surface";
      surfaceId: string;
      messages: import("@/lib/utils").DataRecord[];
    }
  | { kind: "done"; status: AssistantTurnStatus }
  | { kind: "error"; message: string; code?: string | null };

export interface AssistantStreamEventPayload {
  runId: string;
  threadId: string;
  messageId: string;
  event: AssistantStreamEventKind;
}

export type TransportMode = "tauri" | "browser-mock";

export interface TuulikTransport {
  readonly mode: TransportMode;
  getDaemonStatus(): Promise<DaemonStatus>;
  listAccounts(): Promise<AccountSummary[]>;
  listCategories(): Promise<CategorySummary[]>;
  createCategory(input: CreateCategoryInput): Promise<CategorySummary>;
  updateCategory(input: UpdateCategoryInput): Promise<CategorySummary>;
  deleteCategory(input: DeleteCategoryInput): Promise<DeleteCategoryResult>;
  listPendingApprovals(): Promise<ApprovalProposalSummary[]>;
  getAiRoutingStatus(): Promise<AiRoutingStatus>;
  listCredentials(): Promise<CredentialSummary[]>;
  saveCredential(input: SaveCredentialInput): Promise<CredentialSummary>;
  deleteCredential(input: DeleteCredentialInput): Promise<DeleteCredentialResult>;
  copyCredentialSecret(input: CopyCredentialSecretInput): Promise<CopyCredentialSecretResult>;
  detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection>;
  createAccount(input: CreateAccountInput): Promise<AccountSummary>;
  triggerAccountSync(input?: TriggerAccountSyncInput): Promise<TriggerAccountSyncResult>;
  resetMessageCache?(input?: ResetMessageCacheInput): Promise<ResetMessageCacheResult>;
  listMessages(input?: ListMessagesInput): Promise<ListMessagesResult>;
  searchMessages(input: SearchMessagesInput): Promise<MessageSearchHit[]>;
  getMessageDetail(input: GetMessageDetailInput): Promise<MessageDetail>;
  markMessageRead(input: MarkMessageReadInput): Promise<MarkMessageReadResult>;
  getAiConfig(): Promise<AiEngineConfig>;
  saveAiConfig(input: SaveAiConfigInput): Promise<AiEngineConfig>;
  probeAiSlot(input: ProbeAiSlotInput): Promise<AiProbeResult>;
  listAiModels(input: ListAiModelsInput): Promise<ListAiModelsResult>;
  triageAllMessages?(input?: TriageAllMessagesInput): Promise<TriageAllMessagesResult>;
  getBatchTriageStatus?(): Promise<BatchTriageStatus>;
  cancelBatchTriage?(): Promise<CancelBatchTriageResult>;
  getLayaRuntimeStatus?(): Promise<LayaRuntimeStatus>;
  downloadLayaModel?(input?: DownloadLayaModelInput): Promise<DownloadLayaModelResult>;
  cancelLayaDownload?(): Promise<CancelLayaDownloadResult>;
  deleteLayaModel?(): Promise<DeleteLayaModelResult>;
  getLocalLlmRuntimeStatus?(): Promise<LocalLlmRuntimeStatus>;
  downloadLocalLlm?(input?: DownloadLocalLlmInput): Promise<DownloadLocalLlmResult>;
  cancelLocalLlmDownload?(): Promise<CancelLocalLlmDownloadResult>;
  deleteLocalLlm?(input?: DeleteLocalLlmInput): Promise<DeleteLocalLlmResult>;
  getAcpConfig(): Promise<AcpConfig>;
  saveAcpConfig(input: SaveAcpConfigInput): Promise<AcpConfig>;
  probeAcpConnection(input?: ProbeAcpConnectionInput): Promise<ProbeAcpConnectionResult>;
  authenticateAcpAgent(input: AuthenticateAcpInput): Promise<AuthenticateAcpResult>;
  launchAiCliLogin?(input: LaunchAiCliLoginInput): Promise<LaunchAiCliLoginResult>;
  detectLocalAiTools?(): Promise<DetectLocalAiToolsResult>;
  listAcpModels?(input?: ListAcpModelsInput): Promise<ListAiModelsResult>;
  sendAcpTestEvent?(input?: SendAcpTestEventInput): Promise<SendAcpTestEventResult>;
  listRules(): Promise<RuleListResponse>;
  markMessageTriage(input: MarkMessageTriageInput): Promise<TriageMarkResult>;
  deleteRule(input: DeleteRuleInput): Promise<DeleteRuleResult>;
  getNotificationPolicy(): Promise<NotificationPolicy>;
  saveNotificationPolicy(input: SaveNotificationPolicyInput): Promise<NotificationPolicy>;
  recordMessageBehavior(input: RecordMessageBehaviorInput): Promise<RecordMessageBehaviorResult>;
  getAnalysisStats(input?: GetAnalysisStatsInput): Promise<AnalysisStats>;
  listDistillationRuns(input?: ListDistillationRunsInput): Promise<ListDistillationRunsResult>;
  runDistillation(input: RunDistillationInput): Promise<DistillationRunSummary>;
  rollbackDistillationRun(
    input: RollbackDistillationRunInput,
  ): Promise<RollbackDistillationRunResult>;
  updateUserProfilePrompt(
    input: UpdateUserProfilePromptInput,
  ): Promise<UpdateUserProfilePromptResult>;
  planCleanup(input: PlanCleanupInput): Promise<CleanupPlan>;
  executeCleanup(input: ExecuteCleanupInput): Promise<CleanupExecutionResult>;
  resolveApprovalBatch(input: ResolveApprovalBatchInput): Promise<ResolveApprovalBatchResult>;
  unsubscribeSender(input: UnsubscribeSenderInput): Promise<UnsubscribeSenderResult>;
  getFolderCounts(input?: GetFolderCountsInput): Promise<FolderCounts>;
  setMessageStarred(input: SetMessageStarredInput): Promise<SetMessageStarredResult>;
  restoreMessages(input: RestoreMessagesInput): Promise<BatchMessageMutationResult>;
  reportSpam(input: ReportSpamInput): Promise<BatchMessageMutationResult>;
  markNotSpam(input: MarkNotSpamInput): Promise<BatchMessageMutationResult>;
  testAccountConnection(input: TestAccountConnectionInput): Promise<TestAccountConnectionResult>;
  startOAuthLogin(input: StartOAuthLoginInput): Promise<StartOAuthLoginResult>;
  cancelOAuthLogin?(input: CancelOAuthLoginInput): Promise<CancelOAuthLoginResult>;
  reauthorizeAccount?(input: ReauthorizeAccountInput): Promise<AccountSummary>;
  updateAccount?(input: UpdateAccountInput): Promise<AccountSummary>;
  deleteAccount(input: DeleteAccountInput): Promise<DeleteAccountResult>;
  getAutostartStatus(): Promise<AutostartStatus>;
  setAutostartEnabled(input: SetAutostartEnabledInput): Promise<AutostartStatus>;
  consumePendingNotificationTarget(): Promise<NotificationNavigationEvent | null>;
  getOsNotificationPermissionStatus(): Promise<OsNotificationPermissionStatus>;
  requestOsNotificationPermission(): Promise<OsNotificationPermissionStatus>;
  openOsNotificationSettings(): Promise<OpenOsNotificationSettingsResult>;
  sendQuickReply(input: SendQuickReplyInput): Promise<SendQuickReplyResult>;
  listComposeDrafts?(): Promise<ComposeDraft[]>;
  saveComposeDraft?(input: SaveComposeDraftInput): Promise<ComposeDraft>;
  deleteComposeDraft?(input: DeleteComposeDraftInput): Promise<DeleteComposeDraftResult>;
  sendMail?(input: SendMailInput): Promise<SendMailResult>;
  downloadMessageAttachment?(
    input: DownloadMessageAttachmentInput,
  ): Promise<DownloadMessageAttachmentResult>;
  listDigestBatchMessages(input: ListDigestBatchInput): Promise<ListDigestBatchResponseDto>;
  getOutboundReply(input: GetOutboundReplyInput): Promise<FailedReplyDraftDto | null>;
  listFolderSyncStates(input?: ListFolderSyncStatesInput): Promise<ListFolderSyncStatesResult>;
  copyMessageOtp(input: CopyMessageOtpInput): Promise<CopyMessageOtpResult>;
  getApprovalPolicy(): Promise<ApprovalPolicy>;
  saveApprovalPolicy(input: SaveApprovalPolicyInput): Promise<ApprovalPolicy>;
  consumePendingApprovalReview?(): Promise<ApprovalReviewWakePayload | null>;
  openApprovalWindow?(): Promise<void>;
  closeApprovalWindow?(): Promise<void>;
  focusMessageInMainWindow?(params: {
    messageId: string;
    accountId?: string | null;
    folderRole?: string | null;
  }): Promise<void>;
  listAuditLogs(input?: ListAuditLogsInput): Promise<ListAuditLogsResult>;
  undoAuditAction(input: UndoAuditActionInput): Promise<UndoAuditActionResult>;
  getCliInstallStatus(): Promise<CliInstallStatus>;
  installCliCommand(): Promise<CliInstallStatus>;
  uninstallCliCommand(): Promise<CliInstallStatus>;
  listMcpIntegrations?(): Promise<McpIntegrationsList>;
  installMcpIntegration?(clientId: string): Promise<McpIntegrationItem>;
  uninstallMcpIntegration?(clientId: string): Promise<McpIntegrationItem>;
  openExternalUrl?(url: string): Promise<void>;
  copyExternalUrl?(url: string): Promise<void>;
  getUpdateSettings?(): Promise<UpdateSettingsDto>;
  saveUpdateSettings?(input: SaveUpdateSettingsInput): Promise<UpdateSettingsDto>;
  checkForUpdates?(input?: CheckForUpdatesInput): Promise<AppUpdateCheckDto>;
  downloadAppUpdate?(): Promise<DownloadAppUpdateResultDto>;
  cancelAppUpdateDownload?(): Promise<boolean>;
  applyAppUpdate?(): Promise<AppUpdateApplyDto>;
  skipUpdateVersion?(version: string): Promise<UpdateSettingsDto>;
  consumePendingUpdateEvent?(): Promise<PendingUpdateWakeDto>;
  subscribeDaemonEvents?(
    handler: (event: { payload: DaemonEventPayload }) => void,
  ): Promise<() => void> | (() => void);
  getThreadMessages?(input: GetThreadMessagesInput): Promise<ThreadMessagesResponse>;
  translateMessage?(input: TranslateMessageInput): Promise<MessageTranslation>;
  getMessageTranslation?(input: GetMessageTranslationInput): Promise<MessageTranslation | null>;
  listAssistantThreads?(input?: { limit?: number }): Promise<AssistantThreadSummary[]>;
  getAssistantThread?(threadId: string): Promise<AssistantThreadDetail>;
  createAssistantThread?(input?: {
    title?: string | null;
    boundMessageId?: string | null;
    boundThreadId?: string | null;
  }): Promise<AssistantThreadSummary>;
  deleteAssistantThread?(threadId: string): Promise<{ deleted: boolean }>;
  revertAssistantMessage?(
    input: RevertAssistantMessageInput,
  ): Promise<RevertAssistantMessageResult>;
  sendAssistantMessage?(input: SendAssistantMessageInput): Promise<SendAssistantMessageResponse>;
  cancelAssistantRun?(runId: string): Promise<{ cancelled: boolean }>;
  executeAssistantA2uiAction?(
    input: ExecuteAssistantA2uiActionInput,
  ): Promise<ExecuteAssistantA2uiActionResponse>;
  recordAssistantRepairLesson?(
    input: RecordAssistantRepairLessonInput,
  ): Promise<RecordAssistantRepairLessonResponse>;
  getPrivacySettings?(): Promise<PrivacySettings>;
  savePrivacySettings?(settings: PrivacySettings): Promise<PrivacySettings>;
  getMessageOtpDisplay?(messageId: string): Promise<MessageOtpDisplay>;
  reportDiagnosticEvent?(input: ReportDiagnosticEventInput): Promise<ReportDiagnosticEventResult>;
}
