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

export const TUULIK_COMMANDS = {
  getDaemonStatus: "get_daemon_status",
  listAccounts: "list_accounts",
  listCategories: "list_categories",
  listPendingApprovals: "list_pending_approvals",
  getAiRoutingStatus: "get_ai_routing_status",
  listCredentials: "list_credentials",
  saveCredential: "save_credential",
  deleteCredential: "delete_credential",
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
}
