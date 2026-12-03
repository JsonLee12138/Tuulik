import { invoke } from "@tauri-apps/api/core";
import {
  TUULIK_COMMANDS,
  type AccountSummary,
  type AiEngineConfig,
  type AiProbeResult,
  type AiRoutingStatus,
  type AnalysisStats,
  type ApprovalProposalSummary,
  type CategorySummary,
  type CleanupExecutionResult,
  type CleanupPlan,
  type CreateAccountInput,
  type CredentialSummary,
  type DaemonStatus,
  type DeleteCredentialInput,
  type DeleteCredentialResult,
  type DeleteRuleInput,
  type DeleteRuleResult,
  type DetectMailProviderInput,
  type DistillationRunSummary,
  type ExecuteCleanupInput,
  type GetAnalysisStatsInput,
  type GetMessageDetailInput,
  type ListDistillationRunsInput,
  type ListDistillationRunsResult,
  type ListMessagesInput,
  type ListMessagesResult,
  type MarkMessageReadInput,
  type MarkMessageReadResult,
  type MarkMessageTriageInput,
  type MessageDetail,
  type MessageSearchHit,
  type NotificationPolicy,
  type PlanCleanupInput,
  type ProbeAiSlotInput,
  type ProviderDetection,
  type RecordMessageBehaviorInput,
  type RecordMessageBehaviorResult,
  type ResolveApprovalBatchInput,
  type ResolveApprovalBatchResult,
  type RollbackDistillationRunInput,
  type RollbackDistillationRunResult,
  type RuleListResponse,
  type RunDistillationInput,
  type SaveAiConfigInput,
  type SaveCredentialInput,
  type SaveNotificationPolicyInput,
  type SearchMessagesInput,
  type TriageMarkResult,
  type TriggerAccountSyncInput,
  type TriggerAccountSyncResult,
  type TuulikTransport,
  type UnsubscribeSenderInput,
  type UnsubscribeSenderResult,
} from "./types";

export type TauriInvoker = <T>(
  command: string,
  args?: Record<string, unknown>,
) => Promise<T>;

function compactArgs(entries: Record<string, unknown>): Record<string, unknown> {
  const result: Record<string, unknown> = {};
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

  detectMailProvider(input: DetectMailProviderInput): Promise<ProviderDetection> {
    return this.invoker<ProviderDetection>(TUULIK_COMMANDS.detectMailProvider, {
      email: input.email,
    });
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

  triggerAccountSync(
    input: TriggerAccountSyncInput = {},
  ): Promise<TriggerAccountSyncResult> {
    return this.invoker<TriggerAccountSyncResult>(
      TUULIK_COMMANDS.triggerAccountSync,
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
        unreadOnly: input.unreadOnly,
        limit: input.limit,
        offset: input.offset,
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

  saveNotificationPolicy(
    input: SaveNotificationPolicyInput,
  ): Promise<NotificationPolicy> {
    return this.invoker<NotificationPolicy>(TUULIK_COMMANDS.saveNotificationPolicy, {
      digestIntervalMinutes: input.digestIntervalMinutes,
      digestFixedTimes: input.digestFixedTimes,
      quietHoursEnabled: input.quietHoursEnabled,
      quietHoursStart: input.quietHoursStart,
      quietHoursEnd: input.quietHoursEnd,
      otpBypassQuietHours: input.otpBypassQuietHours,
      otpBypassSilent: input.otpBypassSilent,
    });
  }

  recordMessageBehavior(
    input: RecordMessageBehaviorInput,
  ): Promise<RecordMessageBehaviorResult> {
    return this.invoker<RecordMessageBehaviorResult>(
      TUULIK_COMMANDS.recordMessageBehavior,
      {
        messageId: input.messageId,
        action: input.action,
      },
    );
  }

  getAnalysisStats(input: GetAnalysisStatsInput = {}): Promise<AnalysisStats> {
    return this.invoker<AnalysisStats>(
      TUULIK_COMMANDS.getAnalysisStats,
      compactArgs({
        windowDays: input.windowDays,
      }),
    );
  }

  listDistillationRuns(
    input: ListDistillationRunsInput = {},
  ): Promise<ListDistillationRunsResult> {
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
    });
  }

  rollbackDistillationRun(
    input: RollbackDistillationRunInput,
  ): Promise<RollbackDistillationRunResult> {
    return this.invoker<RollbackDistillationRunResult>(
      TUULIK_COMMANDS.rollbackDistillationRun,
      {
        runId: input.runId,
      },
    );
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

  resolveApprovalBatch(
    input: ResolveApprovalBatchInput,
  ): Promise<ResolveApprovalBatchResult> {
    return this.invoker<ResolveApprovalBatchResult>(
      TUULIK_COMMANDS.resolveApprovalBatch,
      {
        decisions: input.decisions.map((decision) =>
          compactArgs({
            proposalId: decision.proposalId,
            approved: decision.approved,
            reviewerNote: decision.reviewerNote,
          }),
        ),
      },
    );
  }

  unsubscribeSender(
    input: UnsubscribeSenderInput,
  ): Promise<UnsubscribeSenderResult> {
    return this.invoker<UnsubscribeSenderResult>(
      TUULIK_COMMANDS.unsubscribeSender,
      {
        messageId: input.messageId,
      },
    );
  }
}
