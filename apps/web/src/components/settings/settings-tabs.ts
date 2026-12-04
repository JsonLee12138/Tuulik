export type SettingsTab =
  | "general"
  | "accounts"
  | "credentials"
  | "ai"
  | "notifications"
  | "rules"
  | "analytics";

export interface SettingsTabMeta {
  id: SettingsTab;
  label: string;
  shortLabel: string;
  description: string;
}

export const SETTINGS_TAB_ITEMS: ReadonlyArray<SettingsTabMeta> = [
  {
    id: "general",
    label: "通用与外观",
    shortLabel: "通用",
    description: "管理操作系统开机自启动、后台驻留方式与深浅色界面主题",
  },
  {
    id: "accounts",
    label: "邮箱账号",
    shortLabel: "账号",
    description: "查看已连接邮箱账号状态、触发同步、接入新邮箱或解除本地绑定",
  },
  {
    id: "credentials",
    label: "凭据管理",
    shortLabel: "凭据",
    description: "管理 AES-256-GCM 单根主密钥库中的邮箱令牌与 AI API Key 引用",
  },
  {
    id: "ai",
    label: "AI 引擎",
    shortLabel: "AI 引擎",
    description: "配置 L1 DecisionSlot（Laya/Jev）与 L2 GenerativeSlot 双槽位路由",
  },
  {
    id: "notifications",
    label: "风铃通知策略",
    shortLabel: "通知策略",
    description: "配置 Digest 合并摘要节奏、免打扰时段与验证码实时穿透护栏",
  },
  {
    id: "rules",
    label: "规则与 AI 记忆",
    shortLabel: "规则记忆",
    description: "审阅或撤销 L0 零 Token 本地硬规则与语义纠错记忆",
  },
  {
    id: "analytics",
    label: "分析与蒸馏",
    shortLabel: "分析蒸馏",
    description: "查看 L0 拦截率与 Token 节省台账，执行或回滚日/周/月规则蒸馏",
  },
];

const VALID_SETTINGS_TAB_SET = new Set<SettingsTab>(
  SETTINGS_TAB_ITEMS.map((item) => item.id),
);

export function isSettingsTab(value: unknown): value is SettingsTab {
  return typeof value === "string" && VALID_SETTINGS_TAB_SET.has(value as SettingsTab);
}

export function parseSettingsTab(value: unknown): SettingsTab {
  return isSettingsTab(value) ? value : "general";
}

export function getSettingsTabMeta(tab: SettingsTab): SettingsTabMeta {
  return (
    SETTINGS_TAB_ITEMS.find((item) => item.id === tab) ?? SETTINGS_TAB_ITEMS[0]!
  );
}
