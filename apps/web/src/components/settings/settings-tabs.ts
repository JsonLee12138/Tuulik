import { i18n } from "@/lib/i18n";
import { isString, type DataValue } from "@/lib/utils";

export type SettingsTab =
  | "general"
  | "accounts"
  | "credentials"
  | "ai"
  | "acp"
  | "mcp"
  | "notifications"
  | "rules"
  | "analytics";

export type SettingsTabGroup = "workspace" | "intelligence" | "triage";

export const SETTINGS_TAB_GROUPS: ReadonlyArray<SettingsTabGroup> = [
  "workspace",
  "intelligence",
  "triage",
];

export interface SettingsTabMeta {
  id: SettingsTab;
  group: SettingsTabGroup;
  label: string;
  shortLabel: string;
  description: string;
}

const SETTINGS_TAB_IDS: ReadonlyArray<SettingsTab> = [
  "general",
  "accounts",
  "credentials",
  "ai",
  "acp",
  "mcp",
  "notifications",
  "rules",
  "analytics",
];

const VALID_SETTINGS_TAB_SET = new Set<string>(SETTINGS_TAB_IDS);

export function parseSettingsTab(value: DataValue | undefined): SettingsTab {
  if (!isString(value) || !VALID_SETTINGS_TAB_SET.has(value)) {
    return "general";
  }

  return SETTINGS_TAB_IDS.find((tab) => tab === value) ?? "general";
}

export function getSettingsTabMeta(tab: SettingsTab): SettingsTabMeta {
  switch (tab) {
    case "general":
      return {
        id: "general",
        group: "workspace",
        label: i18n.t("settings:tabs.general.label"),
        shortLabel: i18n.t("settings:tabs.general.shortLabel"),
        description: i18n.t("settings:tabs.general.description"),
      };
    case "accounts":
      return {
        id: "accounts",
        group: "workspace",
        label: i18n.t("settings:tabs.accounts.label"),
        shortLabel: i18n.t("settings:tabs.accounts.shortLabel"),
        description: i18n.t("settings:tabs.accounts.description"),
      };
    case "credentials":
      return {
        id: "credentials",
        group: "workspace",
        label: i18n.t("settings:tabs.credentials.label"),
        shortLabel: i18n.t("settings:tabs.credentials.shortLabel"),
        description: i18n.t("settings:tabs.credentials.description"),
      };
    case "ai":
      return {
        id: "ai",
        group: "intelligence",
        label: i18n.t("settings:tabs.ai.label"),
        shortLabel: i18n.t("settings:tabs.ai.shortLabel"),
        description: i18n.t("settings:tabs.ai.description"),
      };
    case "acp":
      return {
        id: "acp",
        group: "intelligence",
        label: i18n.t("settings:tabs.acp.label"),
        shortLabel: i18n.t("settings:tabs.acp.shortLabel"),
        description: i18n.t("settings:tabs.acp.description"),
      };
    case "mcp":
      return {
        id: "mcp",
        group: "intelligence",
        label: i18n.t("settings:tabs.mcp.label"),
        shortLabel: i18n.t("settings:tabs.mcp.shortLabel"),
        description: i18n.t("settings:tabs.mcp.description"),
      };
    case "notifications":
      return {
        id: "notifications",
        group: "triage",
        label: i18n.t("settings:tabs.notifications.label"),
        shortLabel: i18n.t("settings:tabs.notifications.shortLabel"),
        description: i18n.t("settings:tabs.notifications.description"),
      };
    case "rules":
      return {
        id: "rules",
        group: "triage",
        label: i18n.t("settings:tabs.rules.label"),
        shortLabel: i18n.t("settings:tabs.rules.shortLabel"),
        description: i18n.t("settings:tabs.rules.description"),
      };
    case "analytics":
      return {
        id: "analytics",
        group: "triage",
        label: i18n.t("settings:tabs.analytics.label"),
        shortLabel: i18n.t("settings:tabs.analytics.shortLabel"),
        description: i18n.t("settings:tabs.analytics.description"),
      };
  }
}

export function getSettingsTabItems(): ReadonlyArray<SettingsTabMeta> {
  return SETTINGS_TAB_IDS.map((tab) => getSettingsTabMeta(tab));
}
