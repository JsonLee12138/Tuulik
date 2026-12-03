import { invoke } from "@tauri-apps/api/core";
import {
  TUULIK_COMMANDS,
  type AccountSummary,
  type AiEngineConfig,
  type AiProbeResult,
  type AiRoutingStatus,
  type ApprovalProposalSummary,
  type CategorySummary,
  type CreateAccountInput,
  type CredentialSummary,
  type DaemonStatus,
  type DeleteCredentialInput,
  type DeleteCredentialResult,
  type DeleteRuleInput,
  type DeleteRuleResult,
  type DetectMailProviderInput,
  type GetMessageDetailInput,
  type ListMessagesInput,
  type ListMessagesResult,
  type MarkMessageReadInput,
  type MarkMessageReadResult,
  type MarkMessageTriageInput,
  type MessageDetail,
  type MessageSearchHit,
  type NotificationPolicy,
  type ProbeAiSlotInput,
  type ProviderDetection,
  type RuleListResponse,
  type SaveAiConfigInput,
  type SaveCredentialInput,
  type SaveNotificationPolicyInput,
  type SearchMessagesInput,
  type TriageMarkResult,
  type TriggerAccountSyncInput,
  type TriggerAccountSyncResult,
  type TuulikTransport,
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
}
