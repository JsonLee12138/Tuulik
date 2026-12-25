import { invoke } from "@tauri-apps/api/core";
import type { DataValue } from "@/lib/utils";
import {
  TUULIK_COMMANDS,
  type AccountSummary,
  type AcpConfig,
  type AiEngineConfig,
  type AppUpdateApplyDto,
  type AppUpdateCheckDto,
  type AiProbeResult,
  type AiRoutingStatus,
  type AnalysisStats,
  type ApprovalPolicy,
  type ApprovalProposalSummary,
  type ApprovalReviewWakePayload,
  type AuthenticateAcpInput,
  type AuthenticateAcpResult,
  type LaunchAiCliLoginInput,
  type LaunchAiCliLoginResult,
  type AutostartStatus,
  type BatchMessageMutationResult,
  type BatchTriageStatus,
  type CancelBatchTriageResult,
  type CancelLayaDownloadResult,
  type CancelLocalLlmDownloadResult,
  type CancelOAuthLoginInput,
  type CancelOAuthLoginResult,
  type CategorySummary,
  type CheckForUpdatesInput,
  type CleanupExecutionResult,
  type CleanupPlan,
  type CliInstallStatus,
  type ComposeAttachment,
  type ComposeDraft,
  type CopyCredentialSecretInput,
  type CopyCredentialSecretResult,
  type CopyMessageOtpInput,
  type CopyMessageOtpResult,
  type CreateAccountInput,
  type CreateCategoryInput,
  type CredentialSummary,
  type DaemonStatus,
  type DecisionSlotConfig,
  type DeleteAccountInput,
  type DeleteAccountResult,
  type DeleteCategoryInput,
  type DeleteCategoryResult,
  type DeleteComposeDraftInput,
  type DeleteComposeDraftResult,
  type DeleteCredentialInput,
  type DeleteCredentialResult,
  type DeleteLayaModelResult,
  type DeleteLocalLlmInput,
  type DeleteLocalLlmResult,
  type DeleteRuleInput,
  type DeleteRuleResult,
  type DetectLocalAiToolsResult,
  type DetectMailProviderInput,
  type DistillationRunSummary,
  type DownloadAppUpdateResultDto,
  type DownloadLayaModelInput,
  type DownloadLayaModelResult,
  type DownloadLocalLlmInput,
  type DownloadLocalLlmResult,
  type DownloadMessageAttachmentInput,
  type DownloadMessageAttachmentResult,
  type ExecuteCleanupInput,
  type FailedReplyDraftDto,
  type FolderCounts,
  type GenerativeSlotConfig,
  type GetAnalysisStatsInput,
  type GetFolderCountsInput,
  type GetMessageDetailInput,
  type GetOutboundReplyInput,
  type LayaRuntimeStatus,
  type ListAcpModelsInput,
  type LocalLlmRuntimeStatus,
  type ListAiModelsInput,
  type ListAiModelsResult,
  type ListAuditLogsInput,
  type ListAuditLogsResult,
  type ListDigestBatchInput,
  type ListDigestBatchResponseDto,
  type ListDistillationRunsInput,
  type ListDistillationRunsResult,
  type ListFolderSyncStatesInput,
  type ListFolderSyncStatesResult,
  type ListMessagesInput,
  type ListMessagesResult,
  type McpIntegrationItem,
  type McpIntegrationsList,
  type MarkMessageReadInput,
  type MarkMessageReadResult,
  type MarkMessageTriageInput,
  type MarkNotSpamInput,
  type MessageDetail,
  type MessageSearchHit,
  type NotificationNavigationEvent,
  type NotificationPolicy,
  type OpenOsNotificationSettingsResult,
  type OsNotificationPermissionStatus,
  type PendingUpdateWakeDto,
  type PlanCleanupInput,
  type ProbeAcpConnectionInput,
  type ProbeAcpConnectionResult,
  type ProbeAiSlotInput,
  type ProviderDetection,
  type ReauthorizeAccountInput,
  type RecordMessageBehaviorInput,
  type RecordMessageBehaviorResult,
  type ReportSpamInput,
  type ResetMessageCacheInput,
  type ResetMessageCacheResult,
  type ResolveApprovalBatchInput,
  type ResolveApprovalBatchResult,
  type RestoreMessagesInput,
  type RollbackDistillationRunInput,
  type RollbackDistillationRunResult,
  type RuleListResponse,
  type RunDistillationInput,
  type SaveAcpConfigInput,
  type SaveAiConfigInput,
  type SaveApprovalPolicyInput,
  type SaveComposeDraftInput,
  type SaveCredentialInput,
  type SaveNotificationPolicyInput,
  type SaveUpdateSettingsInput,
  type SearchMessagesInput,
  type SendAcpTestEventInput,
  type SendAcpTestEventResult,
  type SendMailInput,
  type SendMailResult,
  type SendQuickReplyInput,
  type SendQuickReplyResult,
  type SetAutostartEnabledInput,
  type SetMessageStarredInput,
  type SetMessageStarredResult,
  type StartOAuthLoginInput,
  type StartOAuthLoginResult,
  type TestAccountConnectionInput,
  type TestAccountConnectionResult,
  type TriageAllMessagesInput,
  type TriageAllMessagesResult,
  type TriageMarkResult,
  type TriggerAccountSyncInput,
  type TriggerAccountSyncResult,
  type TuulikTransport,
  type UndoAuditActionInput,
  type UndoAuditActionResult,
  type UnsubscribeSenderInput,
  type UnsubscribeSenderResult,
  type UpdateAccountInput,
  type UpdateCategoryInput,
  type UpdateSettingsDto,
  type UpdateUserProfilePromptInput,
  type UpdateUserProfilePromptResult,
} from "./types";

type TauriCommandArgValue =
  | DataValue
  | DecisionSlotConfig
  | GenerativeSlotConfig
  | AcpConfig
  | ComposeAttachment[]
  | TauriCommandArgs
  | TauriCommandArgs[];

export interface TauriCommandArgs {
  [key: string]: TauriCommandArgValue;
}

export type TauriInvoker = <T>(command: string, args?: TauriCommandArgs) => Promise<T>;

function compactArgs(entries: TauriCommandArgs): TauriCommandArgs {
  const result: TauriCommandArgs = {};

  for (const [key, value] of Object.entries(entries)) {
    if (value !== undefined) {
      result[key] = value;
    }
  }

  return result;
}

export class TauriTransport implements TuulikTransport {
  readonly mode = "tauri" as const;
  private readonly invoker: TauriInvoker;

  constructor(invoker: TauriInvoker = invoke) {
    this.invoker = invoker;
  }

  getDaemonStatus(): Promise<DaemonStatus> {
    return this.invoker<DaemonStatus>(TUULIK_COMMANDS.getDaemonStatus);
  }

  listAccounts(): Promise<AccountSummary[]> {
    return this.invoker<AccountSummary[]>(TUULIK_COMMANDS.listAccounts);
  }

  listCategories(): Promise<CategorySummary[]> {
    return this.invoker<CategorySummary[]>(TUULIK_COMMANDS.listCategories);
  }

  createCategory(input: CreateCategoryInput): Promise<CategorySummary> {
    return this.invoker<CategorySummary>(
      TUULIK_COMMANDS.createCategory,
      compactArgs({
        id: input.id,
        name: input.name,
        descriptionPrompt: input.descriptionPrompt,
        defaultUrgency: input.defaultUrgency,
        defaultMerge: input.defaultMerge,
        colorToken: input.colorToken,
        sortOrder: input.sortOrder,
      }),
    );
  }

  updateCategory(input: UpdateCategoryInput): Promise<CategorySummary> {
    return this.invoker<CategorySummary>(
      TUULIK_COMMANDS.updateCategory,
      compactArgs({
        categoryId: input.categoryId,
        name: input.name,
        descriptionPrompt: input.descriptionPrompt,
        defaultUrgency: input.defaultUrgency,
        defaultMerge: input.defaultMerge,
        colorToken: input.colorToken,
        sortOrder: input.sortOrder,
      }),
    );
  }

  deleteCategory(input: DeleteCategoryInput): Promise<DeleteCategoryResult> {
    return this.invoker<DeleteCategoryResult>(
      TUULIK_COMMANDS.deleteCategory,
      compactArgs({
        categoryId: input.categoryId,
        fallbackCategoryId: input.fallbackCategoryId,
      }),
    );
  }

  listPendingApprovals(): Promise<ApprovalProposalSummary[]> {
    return this.invoker<ApprovalProposalSummary[]>(TUULIK_COMMANDS.listPendingApprovals);
  }

  getAiRoutingStatus(): Promise<AiRoutingStatus> {
    return this.invoker<AiRoutingStatus>(TUULIK_COMMANDS.getAiRoutingStatus);
  }

  listCredentials(): Promise<CredentialSummary[]> {
    return this.invoker<CredentialSummary[]>(TUULIK_COMMANDS.listCredentials);
  }

  saveCredential(input: SaveCredentialInput): Promise<CredentialSummary> {
    return this.invoker<CredentialSummary>(TUULIK_COMMANDS.saveCredential, {
      id: input.id,
      label: input.label,
      kind: input.kind,
      accountOrProvider: input.accountOrProvider,
      secret: input.secret,
    });
  }

  deleteCredential(input: DeleteCredentialInput): Promise<DeleteCredentialResult> {
    return this.invoker<DeleteCredentialResult>(TUULIK_COMMANDS.deleteCredential, {
      id: input.id,
    });
  }

  copyCredentialSecret(input: CopyCredentialSecretInput): Promise<CopyCredentialSecretResult> {
    return this.invoker<CopyCredentialSecretResult>(TUULIK_COMMANDS.copyCredentialSecret, {
      id: input.id,
    });
  }

  detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection> {
    return this.invoker<ProviderDetection>(
      TUULIK_COMMANDS.detectMailProvider,
      compactArgs({
        email: input.email,
        providerId: input.providerId,
      }),
    );
  }

  createAccount(input: CreateAccountInput): Promise<AccountSummary> {
    return this.invoker<AccountSummary>(
      TUULIK_COMMANDS.createAccount,
      compactArgs({
        email: input.email,
        displayName: input.displayName,
        providerId: input.providerId,
        authMode: input.authMode,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
        secret: input.secret,
      }),
    );
  }

  triggerAccountSync(input: TriggerAccountSyncInput = {}): Promise<TriggerAccountSyncResult> {
    return this.invoker<TriggerAccountSyncResult>(
      TUULIK_COMMANDS.triggerAccountSync,
      compactArgs({
        accountId: input.accountId,
        folderRole: input.folderRole,
        fetchOlder: input.fetchOlder,
      }),
    );
  }

  resetMessageCache(input: ResetMessageCacheInput = {}): Promise<ResetMessageCacheResult> {
    return this.invoker<ResetMessageCacheResult>(
      TUULIK_COMMANDS.resetMessageCache,
      compactArgs({
        accountId: input.accountId,
      }),
    );
  }

  listMessages(input: ListMessagesInput = {}): Promise<ListMessagesResult> {
    return this.invoker<ListMessagesResult>(
      TUULIK_COMMANDS.listMessages,
      compactArgs({
        accountId: input.accountId,
        categoryId: input.categoryId,
        folderRole: input.folderRole,
        unreadOnly: input.unreadOnly,
        limit: input.limit,
        offset: input.offset,
        cursor: input.cursor ?? undefined,
        groupByThread: input.groupByThread,
      }),
    );
  }

  searchMessages(input: SearchMessagesInput): Promise<MessageSearchHit[]> {
    return this.invoker<MessageSearchHit[]>(
      TUULIK_COMMANDS.searchMessages,
      compactArgs({
        query: input.query,
        accountId: input.accountId,
        categoryId: input.categoryId,
        limit: input.limit,
      }),
    );
  }

  getMessageDetail(input: GetMessageDetailInput): Promise<MessageDetail> {
    return this.invoker<MessageDetail>(TUULIK_COMMANDS.getMessageDetail, {
      messageId: input.messageId,
    });
  }

  markMessageRead(input: MarkMessageReadInput): Promise<MarkMessageReadResult> {
    return this.invoker<MarkMessageReadResult>(TUULIK_COMMANDS.markMessageRead, {
      messageId: input.messageId,
      isRead: input.isRead,
    });
  }

  getAiConfig(): Promise<AiEngineConfig> {
    return this.invoker<AiEngineConfig>(TUULIK_COMMANDS.getAiConfig);
  }

  saveAiConfig(input: SaveAiConfigInput): Promise<AiEngineConfig> {
    return this.invoker<AiEngineConfig>(TUULIK_COMMANDS.saveAiConfig, {
      decisionSlot: input.decisionSlot,
      generativeSlot: input.generativeSlot,
      globalPreferencePrompt: input.globalPreferencePrompt,
      otpBypassSilent: input.otpBypassSilent,
    });
  }

  probeAiSlot(input: ProbeAiSlotInput): Promise<AiProbeResult> {
    return this.invoker<AiProbeResult>(
      TUULIK_COMMANDS.probeAiSlot,
      compactArgs({
        slot: input.slot,
        modelOverride: input.modelOverride,
      }),
    );
  }

  listAiModels(input: ListAiModelsInput): Promise<ListAiModelsResult> {
    return this.invoker<ListAiModelsResult>(
      TUULIK_COMMANDS.listAiModels,
      compactArgs({
        slot: input.slot,
        provider: input.provider,
        endpoint: input.endpoint,
        credentialId: input.credentialId ?? null,
        apiKey: input.apiKey ?? null,
        cliPreset: input.cliPreset ?? null,
        cliCommand: input.cliCommand ?? null,
      }),
    );
  }

  triageAllMessages(input: TriageAllMessagesInput = {}): Promise<TriageAllMessagesResult> {
    return this.invoker<TriageAllMessagesResult>(
      TUULIK_COMMANDS.triageAllMessages,
      compactArgs({
        accountId: input.accountId,
        scope: input.scope,
        includeAlreadyTriaged: input.includeAlreadyTriaged,
        limit: input.limit,
      }),
    );
  }

  getBatchTriageStatus(): Promise<BatchTriageStatus> {
    return this.invoker<BatchTriageStatus>(TUULIK_COMMANDS.getBatchTriageStatus);
  }

  cancelBatchTriage(): Promise<CancelBatchTriageResult> {
    return this.invoker<CancelBatchTriageResult>(TUULIK_COMMANDS.cancelBatchTriage);
  }

  getLayaRuntimeStatus(): Promise<LayaRuntimeStatus> {
    return this.invoker<LayaRuntimeStatus>(TUULIK_COMMANDS.getLayaRuntimeStatus);
  }

  downloadLayaModel(input: DownloadLayaModelInput = {}): Promise<DownloadLayaModelResult> {
    return this.invoker<DownloadLayaModelResult>(
      TUULIK_COMMANDS.downloadLayaModel,
      compactArgs({
        variant: input.variant,
        mirror: input.mirror,
      }),
    );
  }

  cancelLayaDownload(): Promise<CancelLayaDownloadResult> {
    return this.invoker<CancelLayaDownloadResult>(TUULIK_COMMANDS.cancelLayaDownload);
  }

  deleteLayaModel(): Promise<DeleteLayaModelResult> {
    return this.invoker<DeleteLayaModelResult>(TUULIK_COMMANDS.deleteLayaModel);
  }

  getLocalLlmRuntimeStatus(): Promise<LocalLlmRuntimeStatus> {
    return this.invoker<LocalLlmRuntimeStatus>(TUULIK_COMMANDS.getLocalLlmRuntimeStatus);
  }

  downloadLocalLlm(input: DownloadLocalLlmInput = {}): Promise<DownloadLocalLlmResult> {
    return this.invoker<DownloadLocalLlmResult>(
      TUULIK_COMMANDS.downloadLocalLlm,
      compactArgs({
        tier: input.tier,
        mirror: input.mirror,
      }),
    );
  }

  cancelLocalLlmDownload(): Promise<CancelLocalLlmDownloadResult> {
    return this.invoker<CancelLocalLlmDownloadResult>(TUULIK_COMMANDS.cancelLocalLlmDownload);
  }

  deleteLocalLlm(input: DeleteLocalLlmInput = {}): Promise<DeleteLocalLlmResult> {
    return this.invoker<DeleteLocalLlmResult>(
      TUULIK_COMMANDS.deleteLocalLlm,
      compactArgs({
        tier: input.tier ?? undefined,
      }),
    );
  }

  getAcpConfig(): Promise<AcpConfig> {
    return this.invoker<AcpConfig>(TUULIK_COMMANDS.getAcpConfig);
  }

  saveAcpConfig(input: SaveAcpConfigInput): Promise<AcpConfig> {
    return this.invoker<AcpConfig>(TUULIK_COMMANDS.saveAcpConfig, {
      config: input,
    });
  }

  probeAcpConnection(input: ProbeAcpConnectionInput = {}): Promise<ProbeAcpConnectionResult> {
    return this.invoker<ProbeAcpConnectionResult>(
      TUULIK_COMMANDS.probeAcpConnection,
      compactArgs({
        config: input.config ?? null,
      }),
    );
  }

  authenticateAcpAgent(input: AuthenticateAcpInput): Promise<AuthenticateAcpResult> {
    return this.invoker<AuthenticateAcpResult>(
      TUULIK_COMMANDS.authenticateAcpAgent,
      compactArgs({
        methodId: input.methodId,
        config: input.config ?? null,
      }),
    );
  }

  launchAiCliLogin(input: LaunchAiCliLoginInput): Promise<LaunchAiCliLoginResult> {
    return this.invoker<LaunchAiCliLoginResult>(
      TUULIK_COMMANDS.launchAiCliLogin,
      compactArgs({
        specId: input.specId,
        commandOverride: input.commandOverride ?? null,
        authMethodId: input.authMethodId ?? null,
      }),
    );
  }

  detectLocalAiTools(): Promise<DetectLocalAiToolsResult> {
    return this.invoker<DetectLocalAiToolsResult>(TUULIK_COMMANDS.detectLocalAiTools);
  }

  listAcpModels(input: ListAcpModelsInput = {}): Promise<ListAiModelsResult> {
    return this.invoker<ListAiModelsResult>(
      TUULIK_COMMANDS.listAcpModels,
      compactArgs({
        config: input.config ?? null,
      }),
    );
  }

  sendAcpTestEvent(input: SendAcpTestEventInput = {}): Promise<SendAcpTestEventResult> {
    return this.invoker<SendAcpTestEventResult>(
      TUULIK_COMMANDS.sendAcpTestEvent,
      compactArgs({
        config: input.config ?? null,
        samplePrompt: input.samplePrompt ?? null,
      }),
    );
  }

  listRules(): Promise<RuleListResponse> {
    return this.invoker<RuleListResponse>(TUULIK_COMMANDS.listRules);
  }

  markMessageTriage(input: MarkMessageTriageInput): Promise<TriageMarkResult> {
    return this.invoker<TriageMarkResult>(
      TUULIK_COMMANDS.markMessageTriage,
      compactArgs({
        messageId: input.messageId,
        categoryId: input.categoryId,
        urgency: input.urgency,
        scope: input.scope,
        userNote: input.userNote,
      }),
    );
  }

  deleteRule(input: DeleteRuleInput): Promise<DeleteRuleResult> {
    return this.invoker<DeleteRuleResult>(TUULIK_COMMANDS.deleteRule, {
      ruleId: input.ruleId,
    });
  }

  getNotificationPolicy(): Promise<NotificationPolicy> {
    return this.invoker<NotificationPolicy>(TUULIK_COMMANDS.getNotificationPolicy);
  }

  saveNotificationPolicy(input: SaveNotificationPolicyInput): Promise<NotificationPolicy> {
    return this.invoker<NotificationPolicy>(
      TUULIK_COMMANDS.saveNotificationPolicy,
      compactArgs({
        digestIntervalMinutes: input.digestIntervalMinutes,
        digestFixedTimes: input.digestFixedTimes,
        quietHoursEnabled: input.quietHoursEnabled,
        quietHoursStart: input.quietHoursStart,
        quietHoursEnd: input.quietHoursEnd,
        otpBypassQuietHours: input.otpBypassQuietHours,
        otpBypassSilent: input.otpBypassSilent,
        digestDeliveryMode: input.digestDeliveryMode,
      }),
    );
  }

  recordMessageBehavior(input: RecordMessageBehaviorInput): Promise<RecordMessageBehaviorResult> {
    return this.invoker<RecordMessageBehaviorResult>(TUULIK_COMMANDS.recordMessageBehavior, {
      messageId: input.messageId,
      action: input.action,
    });
  }

  getAnalysisStats(input: GetAnalysisStatsInput = {}): Promise<AnalysisStats> {
    return this.invoker<AnalysisStats>(
      TUULIK_COMMANDS.getAnalysisStats,
      compactArgs({
        windowDays: input.windowDays,
      }),
    );
  }

  listDistillationRuns(input: ListDistillationRunsInput = {}): Promise<ListDistillationRunsResult> {
    return this.invoker<ListDistillationRunsResult>(
      TUULIK_COMMANDS.listDistillationRuns,
      compactArgs({
        limit: input.limit,
      }),
    );
  }

  runDistillation(input: RunDistillationInput): Promise<DistillationRunSummary> {
    return this.invoker<DistillationRunSummary>(TUULIK_COMMANDS.runDistillation, {
      tier: input.tier,
      locale: input.locale ?? null,
    });
  }

  rollbackDistillationRun(
    input: RollbackDistillationRunInput,
  ): Promise<RollbackDistillationRunResult> {
    return this.invoker<RollbackDistillationRunResult>(TUULIK_COMMANDS.rollbackDistillationRun, {
      runId: input.runId,
    });
  }

  updateUserProfilePrompt(
    input: UpdateUserProfilePromptInput,
  ): Promise<UpdateUserProfilePromptResult> {
    return this.invoker<UpdateUserProfilePromptResult>(TUULIK_COMMANDS.updateUserProfilePrompt, {
      promptText: input.promptText,
    });
  }

  planCleanup(input: PlanCleanupInput): Promise<CleanupPlan> {
    return this.invoker<CleanupPlan>(
      TUULIK_COMMANDS.planCleanup,
      compactArgs({
        scope: input.scope,
        accountId: input.accountId,
        categoryId: input.categoryId,
        messageIds: input.messageIds,
        olderThanDays: input.olderThanDays,
        senderEmail: input.senderEmail,
        unreadOnly: input.unreadOnly,
        readOnly: input.readOnly,
        action: input.action,
      }),
    );
  }

  executeCleanup(input: ExecuteCleanupInput): Promise<CleanupExecutionResult> {
    return this.invoker<CleanupExecutionResult>(
      TUULIK_COMMANDS.executeCleanup,
      compactArgs({
        action: input.action,
        messageIds: input.messageIds,
        reason: input.reason,
        urgentInteractive: input.urgentInteractive,
      }),
    );
  }

  resolveApprovalBatch(input: ResolveApprovalBatchInput): Promise<ResolveApprovalBatchResult> {
    return this.invoker<ResolveApprovalBatchResult>(TUULIK_COMMANDS.resolveApprovalBatch, {
      decisions: input.decisions.map((decision) =>
        compactArgs({
          proposalId: decision.proposalId,
          approved: decision.approved,
          reviewerNote: decision.reviewerNote,
        }),
      ),
    });
  }

  unsubscribeSender(input: UnsubscribeSenderInput): Promise<UnsubscribeSenderResult> {
    return this.invoker<UnsubscribeSenderResult>(TUULIK_COMMANDS.unsubscribeSender, {
      messageId: input.messageId,
    });
  }

  getFolderCounts(input: GetFolderCountsInput = {}): Promise<FolderCounts> {
    return this.invoker<FolderCounts>(
      TUULIK_COMMANDS.getFolderCounts,
      compactArgs({
        accountId: input.accountId,
      }),
    );
  }

  setMessageStarred(input: SetMessageStarredInput): Promise<SetMessageStarredResult> {
    return this.invoker<SetMessageStarredResult>(TUULIK_COMMANDS.setMessageStarred, {
      messageIds: input.messageIds,
      isStarred: input.isStarred,
    });
  }

  restoreMessages(input: RestoreMessagesInput): Promise<BatchMessageMutationResult> {
    return this.invoker<BatchMessageMutationResult>(
      TUULIK_COMMANDS.restoreMessages,
      compactArgs({
        messageIds: input.messageIds,
        targetFolder: input.targetFolder,
      }),
    );
  }

  reportSpam(input: ReportSpamInput): Promise<BatchMessageMutationResult> {
    return this.invoker<BatchMessageMutationResult>(TUULIK_COMMANDS.reportSpam, {
      messageIds: input.messageIds,
    });
  }

  markNotSpam(input: MarkNotSpamInput): Promise<BatchMessageMutationResult> {
    return this.invoker<BatchMessageMutationResult>(TUULIK_COMMANDS.markNotSpam, {
      messageIds: input.messageIds,
    });
  }

  testAccountConnection(input: TestAccountConnectionInput): Promise<TestAccountConnectionResult> {
    return this.invoker<TestAccountConnectionResult>(
      TUULIK_COMMANDS.testAccountConnection,
      compactArgs({
        email: input.email,
        providerId: input.providerId,
        authMode: input.authMode,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
        secret: input.secret,
      }),
    );
  }

  startOAuthLogin(input: StartOAuthLoginInput): Promise<StartOAuthLoginResult> {
    return this.invoker<StartOAuthLoginResult>(
      TUULIK_COMMANDS.startOAuthLogin,
      compactArgs({
        providerId: input.providerId,
        accountId: input.accountId,
        emailHint: input.emailHint,
        clientIdOverride: input.clientIdOverride,
        clientSecretOverride: input.clientSecretOverride,
        sessionId: input.sessionId,
        openBrowser: input.openBrowser,
      }),
    );
  }

  cancelOAuthLogin(input: CancelOAuthLoginInput): Promise<CancelOAuthLoginResult> {
    return this.invoker<CancelOAuthLoginResult>(TUULIK_COMMANDS.cancelOAuthLogin, {
      sessionId: input.sessionId,
    });
  }

  reauthorizeAccount(input: ReauthorizeAccountInput): Promise<AccountSummary> {
    return this.invoker<AccountSummary>(
      TUULIK_COMMANDS.reauthorizeAccount,
      compactArgs({
        accountId: input.accountId,
        authMode: input.authMode,
        secret: input.secret,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
      }),
    );
  }

  updateAccount(input: UpdateAccountInput): Promise<AccountSummary> {
    return this.invoker<AccountSummary>(
      TUULIK_COMMANDS.updateAccount,
      compactArgs({
        accountId: input.accountId,
        displayName: input.displayName,
        authMode: input.authMode,
        secret: input.secret,
        imapHost: input.imapHost,
        imapPort: input.imapPort,
        smtpHost: input.smtpHost,
        smtpPort: input.smtpPort,
      }),
    );
  }

  deleteAccount(input: DeleteAccountInput): Promise<DeleteAccountResult> {
    return this.invoker<DeleteAccountResult>(TUULIK_COMMANDS.deleteAccount, {
      accountId: input.accountId,
    });
  }

  getAutostartStatus(): Promise<AutostartStatus> {
    return this.invoker<AutostartStatus>(TUULIK_COMMANDS.getAutostartStatus);
  }

  setAutostartEnabled(input: SetAutostartEnabledInput): Promise<AutostartStatus> {
    return this.invoker<AutostartStatus>(TUULIK_COMMANDS.setAutostartEnabled, {
      enabled: input.enabled,
    });
  }

  consumePendingNotificationTarget(): Promise<NotificationNavigationEvent | null> {
    return this.invoker<NotificationNavigationEvent | null>(
      TUULIK_COMMANDS.consumePendingNotificationTarget,
    );
  }

  getOsNotificationPermissionStatus(): Promise<OsNotificationPermissionStatus> {
    return this.invoker<OsNotificationPermissionStatus>(
      TUULIK_COMMANDS.getOsNotificationPermissionStatus,
    );
  }

  requestOsNotificationPermission(): Promise<OsNotificationPermissionStatus> {
    return this.invoker<OsNotificationPermissionStatus>(
      TUULIK_COMMANDS.requestOsNotificationPermission,
    );
  }

  openOsNotificationSettings(): Promise<OpenOsNotificationSettingsResult> {
    return this.invoker<OpenOsNotificationSettingsResult>(
      TUULIK_COMMANDS.openOsNotificationSettings,
    );
  }

  sendQuickReply(input: SendQuickReplyInput): Promise<SendQuickReplyResult> {
    return this.invoker<SendQuickReplyResult>(
      TUULIK_COMMANDS.sendQuickReply,
      compactArgs({
        parentMessageId: input.parentMessageId,
        bodyText: input.bodyText,
        idempotencyKey: input.idempotencyKey,
      }),
    );
  }

  listComposeDrafts(): Promise<ComposeDraft[]> {
    return this.invoker<ComposeDraft[]>(TUULIK_COMMANDS.listComposeDrafts);
  }

  saveComposeDraft(input: SaveComposeDraftInput): Promise<ComposeDraft> {
    return this.invoker<ComposeDraft>(
      TUULIK_COMMANDS.saveComposeDraft,
      compactArgs({
        id: input.id ?? null,
        accountId: input.accountId,
        to: input.to,
        cc: input.cc,
        bcc: input.bcc,
        subject: input.subject,
        bodyHtml: input.bodyHtml,
        bodyText: input.bodyText,
        attachments: input.attachments,
      }),
    );
  }

  deleteComposeDraft(input: DeleteComposeDraftInput): Promise<DeleteComposeDraftResult> {
    return this.invoker<DeleteComposeDraftResult>(TUULIK_COMMANDS.deleteComposeDraft, {
      draftId: input.draftId,
    });
  }

  sendMail(input: SendMailInput): Promise<SendMailResult> {
    return this.invoker<SendMailResult>(
      TUULIK_COMMANDS.sendMail,
      compactArgs({
        accountId: input.accountId,
        to: input.to,
        cc: input.cc,
        bcc: input.bcc,
        subject: input.subject,
        bodyHtml: input.bodyHtml,
        bodyText: input.bodyText,
        attachments: input.attachments,
        draftId: input.draftId ?? null,
      }),
    );
  }

  downloadMessageAttachment(
    input: DownloadMessageAttachmentInput,
  ): Promise<DownloadMessageAttachmentResult> {
    return this.invoker<DownloadMessageAttachmentResult>(
      TUULIK_COMMANDS.downloadMessageAttachment,
      {
        messageId: input.messageId,
        attachmentId: input.attachmentId,
      },
    );
  }

  listDigestBatchMessages(input: ListDigestBatchInput): Promise<ListDigestBatchResponseDto> {
    return this.invoker<ListDigestBatchResponseDto>(TUULIK_COMMANDS.listDigestBatchMessages, {
      batchId: input.batchId,
    });
  }

  getOutboundReply(input: GetOutboundReplyInput): Promise<FailedReplyDraftDto | null> {
    return this.invoker<FailedReplyDraftDto | null>(TUULIK_COMMANDS.getOutboundReply, {
      replyId: input.replyId,
    });
  }

  listFolderSyncStates(input: ListFolderSyncStatesInput = {}): Promise<ListFolderSyncStatesResult> {
    return this.invoker<ListFolderSyncStatesResult>(
      TUULIK_COMMANDS.listFolderSyncStates,
      compactArgs({
        accountId: input.accountId,
      }),
    );
  }

  copyMessageOtp(input: CopyMessageOtpInput): Promise<CopyMessageOtpResult> {
    return this.invoker<CopyMessageOtpResult>(TUULIK_COMMANDS.copyMessageOtp, {
      messageId: input.messageId,
    });
  }

  getApprovalPolicy(): Promise<ApprovalPolicy> {
    return this.invoker<ApprovalPolicy>(TUULIK_COMMANDS.getApprovalPolicy);
  }

  saveApprovalPolicy(input: SaveApprovalPolicyInput): Promise<ApprovalPolicy> {
    return this.invoker<ApprovalPolicy>(TUULIK_COMMANDS.saveApprovalPolicy, {
      reviewWindows: input.reviewWindows,
      batchThreshold: input.batchThreshold,
      allowUrgentInteractive: input.allowUrgentInteractive,
      urgentCooldownSecs: input.urgentCooldownSecs,
      thresholdCooldownSecs: input.thresholdCooldownSecs,
      proposalTtlSecs: input.proposalTtlSecs,
    });
  }

  consumePendingApprovalReview(): Promise<ApprovalReviewWakePayload | null> {
    return this.invoker<ApprovalReviewWakePayload | null>(
      TUULIK_COMMANDS.consumePendingApprovalReview,
    );
  }

  openApprovalWindow(): Promise<void> {
    return this.invoker<void>(TUULIK_COMMANDS.openApprovalWindow);
  }

  closeApprovalWindow(): Promise<void> {
    return this.invoker<void>(TUULIK_COMMANDS.closeApprovalWindow);
  }

  focusMessageInMainWindow(params: {
    messageId: string;
    accountId?: string | null;
    folderRole?: string | null;
  }): Promise<void> {
    return this.invoker<void>(TUULIK_COMMANDS.focusMessageInMainWindow, {
      messageId: params.messageId,
      accountId: params.accountId ?? null,
      folderRole: params.folderRole ?? null,
    });
  }

  listAuditLogs(input: ListAuditLogsInput = {}): Promise<ListAuditLogsResult> {
    return this.invoker<ListAuditLogsResult>(
      TUULIK_COMMANDS.listAuditLogs,
      compactArgs({
        actor: input.actor,
        action: input.action,
        undoableOnly: input.undoableOnly,
        limit: input.limit,
      }),
    );
  }

  undoAuditAction(input: UndoAuditActionInput): Promise<UndoAuditActionResult> {
    return this.invoker<UndoAuditActionResult>(TUULIK_COMMANDS.undoAuditAction, {
      undoToken: input.undoToken,
    });
  }

  getCliInstallStatus(): Promise<CliInstallStatus> {
    return this.invoker<CliInstallStatus>(TUULIK_COMMANDS.getCliInstallStatus);
  }

  installCliCommand(): Promise<CliInstallStatus> {
    return this.invoker<CliInstallStatus>(TUULIK_COMMANDS.installCliCommand);
  }

  uninstallCliCommand(): Promise<CliInstallStatus> {
    return this.invoker<CliInstallStatus>(TUULIK_COMMANDS.uninstallCliCommand);
  }

  listMcpIntegrations(): Promise<McpIntegrationsList> {
    return this.invoker<McpIntegrationsList>(TUULIK_COMMANDS.listMcpIntegrations);
  }

  installMcpIntegration(clientId: string): Promise<McpIntegrationItem> {
    return this.invoker<McpIntegrationItem>(TUULIK_COMMANDS.installMcpIntegration, { clientId });
  }

  uninstallMcpIntegration(clientId: string): Promise<McpIntegrationItem> {
    return this.invoker<McpIntegrationItem>(TUULIK_COMMANDS.uninstallMcpIntegration, { clientId });
  }

  openExternalUrl(url: string): Promise<void> {
    return this.invoker<void>(TUULIK_COMMANDS.openExternalUrl, { url });
  }

  copyExternalUrl(url: string): Promise<void> {
    return this.invoker<void>(TUULIK_COMMANDS.copyExternalUrl, { url });
  }

  getUpdateSettings(): Promise<UpdateSettingsDto> {
    return this.invoker<UpdateSettingsDto>(TUULIK_COMMANDS.getUpdateSettings);
  }

  saveUpdateSettings(input: SaveUpdateSettingsInput): Promise<UpdateSettingsDto> {
    return this.invoker<UpdateSettingsDto>(
      TUULIK_COMMANDS.saveUpdateSettings,
      compactArgs({
        autoCheck: input.autoCheck,
        includeBeta: input.includeBeta,
        skippedVersion: input.skippedVersion ?? undefined,
        clearSkippedVersion: input.clearSkippedVersion,
      }),
    );
  }

  checkForUpdates(input: CheckForUpdatesInput = {}): Promise<AppUpdateCheckDto> {
    return this.invoker<AppUpdateCheckDto>(
      TUULIK_COMMANDS.checkForUpdates,
      compactArgs({
        includeBeta: input.includeBeta,
        lang: input.lang,
      }),
    );
  }

  downloadAppUpdate(): Promise<DownloadAppUpdateResultDto> {
    return this.invoker<DownloadAppUpdateResultDto>(TUULIK_COMMANDS.downloadAppUpdate);
  }

  cancelAppUpdateDownload(): Promise<boolean> {
    return this.invoker<boolean>(TUULIK_COMMANDS.cancelAppUpdateDownload);
  }

  applyAppUpdate(): Promise<AppUpdateApplyDto> {
    return this.invoker<AppUpdateApplyDto>(TUULIK_COMMANDS.applyAppUpdate);
  }

  skipUpdateVersion(version: string): Promise<UpdateSettingsDto> {
    return this.invoker<UpdateSettingsDto>(TUULIK_COMMANDS.skipUpdateVersion, {
      version,
    });
  }

  consumePendingUpdateEvent(): Promise<PendingUpdateWakeDto> {
    return this.invoker<PendingUpdateWakeDto>(TUULIK_COMMANDS.consumePendingUpdateEvent);
  }

  getThreadMessages(
    input: import("./types").GetThreadMessagesInput,
  ): Promise<import("./types").ThreadMessagesResponse> {
    return this.invoker(TUULIK_COMMANDS.getThreadMessages, {
      req: compactArgs({
        messageId: input.messageId ?? undefined,
        threadId: input.threadId ?? undefined,
        includeTrashedOrSpam: input.includeTrashedOrSpam,
      }),
    });
  }

  translateMessage(
    input: import("./types").TranslateMessageInput,
  ): Promise<import("./types").MessageTranslation> {
    return this.invoker(TUULIK_COMMANDS.translateMessage, {
      req: compactArgs({
        messageId: input.messageId,
        targetLang: input.targetLang ?? undefined,
        force: input.force,
      }),
    });
  }

  getMessageTranslation(
    input: import("./types").GetMessageTranslationInput,
  ): Promise<import("./types").MessageTranslation | null> {
    return this.invoker(TUULIK_COMMANDS.getMessageTranslation, {
      req: {
        messageId: input.messageId,
        targetLang: input.targetLang,
      },
    });
  }

  listAssistantThreads(
    input: { limit?: number } = {},
  ): Promise<import("./types").AssistantThreadSummary[]> {
    return this.invoker(TUULIK_COMMANDS.listAssistantThreads, {
      req: compactArgs({ limit: input.limit }),
    });
  }

  getAssistantThread(threadId: string): Promise<import("./types").AssistantThreadDetail> {
    return this.invoker(TUULIK_COMMANDS.getAssistantThread, { threadId });
  }

  createAssistantThread(
    input: {
      title?: string | null;
      boundMessageId?: string | null;
      boundThreadId?: string | null;
    } = {},
  ): Promise<import("./types").AssistantThreadSummary> {
    return this.invoker(TUULIK_COMMANDS.createAssistantThread, {
      req: compactArgs({
        title: input.title ?? undefined,
        boundMessageId: input.boundMessageId ?? undefined,
        boundThreadId: input.boundThreadId ?? undefined,
      }),
    });
  }

  deleteAssistantThread(threadId: string): Promise<{ deleted: boolean }> {
    return this.invoker(TUULIK_COMMANDS.deleteAssistantThread, { threadId });
  }

  revertAssistantMessage(
    input: import("./types").RevertAssistantMessageInput,
  ): Promise<import("./types").RevertAssistantMessageResult> {
    return this.invoker(TUULIK_COMMANDS.revertAssistantMessage, {
      req: {
        threadId: input.threadId,
        messageId: input.messageId,
      },
    });
  }

  sendAssistantMessage(
    input: import("./types").SendAssistantMessageInput,
  ): Promise<import("./types").SendAssistantMessageResponse> {
    return this.invoker(TUULIK_COMMANDS.sendAssistantMessage, {
      req: compactArgs({
        threadId: input.threadId ?? undefined,
        prompt: input.prompt,
        attachCurrentContext: input.attachCurrentContext,
        contextSnapshot: input.contextSnapshot
          ? compactArgs({
              activeFolder: input.contextSnapshot.activeFolder ?? undefined,
              activeCategoryId: input.contextSnapshot.activeCategoryId ?? undefined,
              searchQuery: input.contextSnapshot.searchQuery ?? undefined,
              messageId: input.contextSnapshot.messageId ?? undefined,
              threadId: input.contextSnapshot.threadId ?? undefined,
              subject: input.contextSnapshot.subject ?? undefined,
            })
          : undefined,
      }),
    });
  }

  cancelAssistantRun(runId: string): Promise<{ cancelled: boolean }> {
    return this.invoker(TUULIK_COMMANDS.cancelAssistantRun, { runId });
  }

  executeAssistantA2uiAction(
    input: import("./types").ExecuteAssistantA2uiActionInput,
  ): Promise<import("./types").ExecuteAssistantA2uiActionResponse> {
    return this.invoker(TUULIK_COMMANDS.executeAssistantA2uiAction, {
      req: {
        ...(input.assistantMessageId
          ? { assistantMessageId: input.assistantMessageId }
          : undefined),
        surfaceId: input.surfaceId,
        actionName: input.actionName,
        context: input.context,
        confirmedInUi: Boolean(input.confirmedInUi),
      },
    });
  }

  recordAssistantRepairLesson(
    input: import("./types").RecordAssistantRepairLessonInput,
  ): Promise<import("./types").RecordAssistantRepairLessonResponse> {
    return this.invoker(TUULIK_COMMANDS.recordAssistantRepairLesson, {
      req: {
        kind: input.kind,
        target: input.target,
        errorCode: input.errorCode ?? null,
        lesson: input.lesson,
      },
    });
  }

  getPrivacySettings(): Promise<import("./types").PrivacySettings> {
    return this.invoker(TUULIK_COMMANDS.getPrivacySettings);
  }

  savePrivacySettings(
    settings: import("./types").PrivacySettings,
  ): Promise<import("./types").PrivacySettings> {
    return this.invoker(TUULIK_COMMANDS.savePrivacySettings, {
      settings: {
        maskOtpInDisplay: settings.maskOtpInDisplay,
        diagnosticsEnabled: settings.diagnosticsEnabled ?? true,
      },
    });
  }

  getMessageOtpDisplay(messageId: string): Promise<import("./types").MessageOtpDisplay> {
    return this.invoker(TUULIK_COMMANDS.getMessageOtpDisplay, { messageId });
  }

  reportDiagnosticEvent(
    input: import("./types").ReportDiagnosticEventInput,
  ): Promise<import("./types").ReportDiagnosticEventResult> {
    return this.invoker(TUULIK_COMMANDS.reportDiagnosticEvent, {
      req: {
        code: input.code,
        level: input.level,
        message: input.message,
        fingerprint: input.fingerprint,
        tags: input.tags,
      },
    });
  }
}
