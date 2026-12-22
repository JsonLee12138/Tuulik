import { formatSenderName } from "@/lib/format";
import type { ThreadMessageItem } from "@/services/transport";

export const TRANSLATION_LANGUAGE_OPTIONS = [
  { code: "zh-CN", nativeLabel: "简体中文" },
  { code: "en", nativeLabel: "English" },
  { code: "ja", nativeLabel: "日本語" },
  { code: "ko", nativeLabel: "한국어" },
  { code: "de", nativeLabel: "Deutsch" },
  { code: "fr", nativeLabel: "Français" },
] as const;

const GENERIC_PROVIDER_SENDER_NAMES = new Set<string>([
  "gmail",
  "gmail / google workspace",
  "google mail",
  "outlook",
  "outlook / microsoft 365",
  "icloud",
  "apple icloud mail",
  "fastmail",
  "yahoo",
  "yahoo mail",
  "qq",
  "qq mail",
  "qq 邮箱",
  "qq邮箱",
  "netease 163 mail",
  "网易 163 邮箱",
  "netease 126 mail",
  "网易 126 邮箱",
  "netease yeah mail",
  "netease enterprise mail",
  "feishu",
  "feishu mail",
  "飞书邮箱",
  "lark",
  "lark mail",
  "alimail",
  "aliyun personal mail",
  "alibaba enterprise / dingtalk mail",
  "阿里邮箱",
  "exmail",
  "tencent exmail",
  "腾讯企业邮",
  "sina",
  "sina mail",
  "新浪邮箱",
  "sohu mail",
  "china mobile 139 mail",
]);

function isGenericProviderSenderName(name: string | null | undefined, fromEmail: string): boolean {
  const trimmed = name?.trim() ?? "";

  if (!trimmed) {
    return true;
  }

  if (trimmed.toLowerCase() === fromEmail.trim().toLowerCase()) {
    return true;
  }

  return GENERIC_PROVIDER_SENDER_NAMES.has(trimmed.toLowerCase());
}

export function resolveThreadSenderDisplayName(
  item: Pick<ThreadMessageItem, "fromName" | "fromEmail">,
  allMessages: readonly Pick<ThreadMessageItem, "fromName" | "fromEmail">[],
): string {
  const ownName = item.fromName?.trim() ?? "";

  if (!isGenericProviderSenderName(ownName, item.fromEmail)) {
    return ownName;
  }

  const targetEmail = item.fromEmail.trim().toLowerCase();

  for (const candidate of allMessages) {
    if (candidate.fromEmail.trim().toLowerCase() !== targetEmail) {
      continue;
    }

    const candidateName = candidate.fromName?.trim() ?? "";

    if (!isGenericProviderSenderName(candidateName, candidate.fromEmail)) {
      return candidateName;
    }
  }

  return formatSenderName(item.fromName, item.fromEmail);
}

export function resolveInitialThreadExpandedSet(
  messages: readonly ThreadMessageItem[],
): Set<string> {
  if (messages.length === 0) {
    return new Set();
  }

  const latest = messages[messages.length - 1];

  return latest ? new Set([latest.id]) : new Set();
}

export function toggleThreadExpandedSet(_current: ReadonlySet<string>, id: string): Set<string> {
  // Single-expand accordion: only one message in the folded thread can stay expanded.
  return new Set([id]);
}

export function getNativeLanguageLabel(code: string): string {
  const match = TRANSLATION_LANGUAGE_OPTIONS.find((opt) => opt.code === code);

  if (match) {
    return match.nativeLabel;
  }

  try {
    const displayNames = new Intl.DisplayNames([code], { type: "language" });
    const resolved = displayNames.of(code);

    if (resolved && resolved.trim().length > 0) {
      return resolved;
    }
  } catch {
    // Ignore unsupported locale/code values.
  }

  return code;
}
