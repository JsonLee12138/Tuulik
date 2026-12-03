import { invoke } from "@tauri-apps/api/core";
import {
  TUULIK_COMMANDS,
  type AccountSummary,
  type AiRoutingStatus,
  type ApprovalProposalSummary,
  type CategorySummary,
  type CredentialSummary,
  type DaemonStatus,
  type DeleteCredentialInput,
  type DeleteCredentialResult,
  type SaveCredentialInput,
  type TuulikTransport,
} from "./types";

export type TauriInvoker = <T>(
  command: string,
  args?: Record<string, unknown>,
) => Promise<T>;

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
}
