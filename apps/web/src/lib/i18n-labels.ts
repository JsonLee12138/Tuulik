import type { FolderFilterRole, MessageFolderRole } from "@/services/transport";
import { i18n } from "@/lib/i18n";

export interface LocalizedFolderMeta {
  role: FolderFilterRole;
  label: string;
  emptyTitle: string;
  emptyDescription: string;
}

const KNOWN_BUILTIN_CATEGORY_NAMES = new Map<string, ReadonlySet<string>>(
  Object.entries({
    verification: new Set(["验证码与安全告警", "Verification & Security"]),
    work: new Set(["核心工作往来", "核心工作", "Work & Priority"]),
    finance: new Set(["账单与云资源", "Finance & Billing"]),
    collab: new Set(["代码与协作动态", "Collaboration"]),
    order: new Set(["订单与物流", "Orders & Shipping"]),
    newsletter: new Set(["订阅与技术周刊", "Newsletters"]),
    promo: new Set(["营销推广", "Promotions"]),
    spam: new Set(["垃圾与欺诈", "垃圾邮件", "Spam & Junk"]),
  }),
);

/**
 * Resolves the localized display name for Tuulik's 8 built-in categories
 * using static `switch` cases so `@x18n/cli` tracks every key cleanly.
 * Customized or user-created category names pass through untouched.
 */
export function getLocalizedCategoryName(categoryId: string, fallbackName?: string | null): string {
  const trimmed = fallbackName?.trim();
  const knownNames = KNOWN_BUILTIN_CATEGORY_NAMES.get(categoryId);

  if (knownNames && trimmed && !knownNames.has(trimmed)) {
    return trimmed;
  }

  switch (categoryId) {
    case "verification":
      return i18n.t("categories:builtIn.verification");
    case "work":
      return i18n.t("categories:builtIn.work");
    case "finance":
      return i18n.t("categories:builtIn.finance");
    case "collab":
      return i18n.t("categories:builtIn.collab");
    case "order":
      return i18n.t("categories:builtIn.order");
    case "newsletter":
      return i18n.t("categories:builtIn.newsletter");
    case "promo":
      return i18n.t("categories:builtIn.promo");
    case "spam":
      return i18n.t("categories:builtIn.spam");
    default: {
      return trimmed && trimmed.length > 0 ? trimmed : categoryId;
    }
  }
}

/**
 * Resolves the localized display name for system mailbox folders (`trash` = 回收站,
 * `spam` = 垃圾信箱) using static `switch` cases.
 */
export function getLocalizedFolderLabel(
  role: FolderFilterRole | MessageFolderRole | (string & {}),
): string {
  switch (role) {
    case "inbox":
      return i18n.t("folders:labels.inbox");
    case "starred":
      return i18n.t("folders:labels.starred");
    case "archive":
      return i18n.t("folders:labels.archive");
    case "spam":
      return i18n.t("folders:labels.spam");
    case "trash":
      return i18n.t("folders:labels.trash");
    case "sent":
      return i18n.t("folders:labels.sent");
    case "drafts":
      return i18n.t("folders:labels.drafts");
    case "all":
      return i18n.t("folders:labels.all");
    default:
      return role;
  }
}

/**
 * Resolves localized folder label and empty-state copy for workbench folder views.
 */
export function getLocalizedFolderMeta(role: FolderFilterRole): LocalizedFolderMeta {
  switch (role) {
    case "inbox":
      return {
        role: "inbox",
        label: i18n.t("folders:labels.inbox"),
        emptyTitle: i18n.t("folders:empty.inbox.title"),
        emptyDescription: i18n.t("folders:empty.inbox.description"),
      };
    case "starred":
      return {
        role: "starred",
        label: i18n.t("folders:labels.starred"),
        emptyTitle: i18n.t("folders:empty.starred.title"),
        emptyDescription: i18n.t("folders:empty.starred.description"),
      };
    case "archive":
      return {
        role: "archive",
        label: i18n.t("folders:labels.archive"),
        emptyTitle: i18n.t("folders:empty.archive.title"),
        emptyDescription: i18n.t("folders:empty.archive.description"),
      };
    case "spam":
      return {
        role: "spam",
        label: i18n.t("folders:labels.spam"),
        emptyTitle: i18n.t("folders:empty.spam.title"),
        emptyDescription: i18n.t("folders:empty.spam.description"),
      };
    case "trash":
      return {
        role: "trash",
        label: i18n.t("folders:labels.trash"),
        emptyTitle: i18n.t("folders:empty.trash.title"),
        emptyDescription: i18n.t("folders:empty.trash.description"),
      };
    case "all":
      return {
        role: "all",
        label: i18n.t("folders:labels.all"),
        emptyTitle: i18n.t("folders:empty.all.title"),
        emptyDescription: i18n.t("folders:empty.all.description"),
      };
  }
}
