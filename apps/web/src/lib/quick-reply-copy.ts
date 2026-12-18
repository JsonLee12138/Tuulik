import { i18n } from "@/lib/i18n";
import { sanitizeCredentialError } from "@/services/queries/credentials";

export const MAX_QUICK_REPLY_CHARS = 4_000;

const FORBIDDEN_INTERNAL_PATTERN =
  /\b[45]\d{2}\b|(?:smtp|imap|starttls|xoauth2|auth\s+plain|auth\s+login|uidvalidity|idempotency_key|uncertain|local_sent|outbound_replies|smtpscopeinsufficient|smtpuncertain)/i;

const CJK_PATTERN = /[\u4e00-\u9fff]/;

export function countQuickReplyChars(text: string): number {
  return Array.from(text).length;
}

export function formatQuickReplyError(cause: unknown, fallback?: string): string {
  const resolvedFallback = fallback ?? i18n.t("composer:errors.sendFailedFallback");
  const sanitized = sanitizeCredentialError(cause, undefined, resolvedFallback).trim();
  const normalized = sanitized.toLowerCase();

  if (
    normalized.includes("smtpscopeinsufficient") ||
    normalized.includes("scope") ||
    normalized.includes("permission") ||
    sanitized.includes("只读") ||
    sanitized.includes("暂不支持发信") ||
    sanitized.includes("发信权限")
  ) {
    return i18n.t("composer:errors.scopeInsufficient");
  }

  if (
    normalized.includes("smtpuncertain") ||
    normalized.includes("uncertain") ||
    sanitized.includes("可能已发出")
  ) {
    return i18n.t("composer:errors.uncertainNotice");
  }

  if (
    /\b53[05]\b/.test(normalized) ||
    normalized.includes("auth") ||
    normalized.includes("token") ||
    normalized.includes("credential") ||
    normalized.includes("password") ||
    sanitized.includes("身份验证") ||
    sanitized.includes("凭据") ||
    sanitized.includes("授权过期") ||
    sanitized.includes("应用专用密码")
  ) {
    return i18n.t("composer:errors.authFailed");
  }

  if (
    normalized.includes("self") ||
    sanitized.includes("向自己") ||
    sanitized.includes("同一邮箱")
  ) {
    return i18n.t("composer:errors.selfReplyUnsupported");
  }

  if (
    normalized.includes("empty") ||
    sanitized.includes("不能为空") ||
    sanitized.includes("请输入回复内容")
  ) {
    return i18n.t("composer:errors.empty");
  }

  if (
    normalized.includes("4000") ||
    normalized.includes("4,000") ||
    sanitized.includes("过长") ||
    sanitized.includes("字以内")
  ) {
    return i18n.t("composer:errors.tooLong");
  }

  if (
    normalized.includes("timeout") ||
    normalized.includes("timed out") ||
    normalized.includes("eof") ||
    normalized.includes("connect") ||
    normalized.includes("proxy") ||
    normalized.includes("tls") ||
    normalized.includes("network") ||
    sanitized.includes("超时") ||
    sanitized.includes("网络") ||
    sanitized.includes("连接")
  ) {
    return i18n.t("composer:errors.networkTimeout");
  }

  if (FORBIDDEN_INTERNAL_PATTERN.test(sanitized)) {
    return resolvedFallback;
  }

  return CJK_PATTERN.test(sanitized) ? sanitized : resolvedFallback;
}

export interface QuickReplyToastContent {
  type: "success" | "warning" | "error";
  title: string;
  description: string;
}

export function getQuickReplyToastContent(payload: {
  status: string;
  recipientEmail?: string | null;
  errorMessage?: string | null;
}): QuickReplyToastContent {
  if (payload.status === "sent") {
    const recipient = payload.recipientEmail?.trim();

    return {
      type: "success",
      title: i18n.t("composer:toasts.sentTitle"),
      description: recipient
        ? i18n.t("composer:toasts.sentDescriptionWithRecipient", { recipient })
        : i18n.t("composer:toasts.sentDescriptionFallback"),
    };
  }

  if (payload.status === "uncertain") {
    return {
      type: "warning",
      title: i18n.t("composer:toasts.uncertainTitle"),
      description: i18n.t("composer:errors.uncertainNotice"),
    };
  }

  return {
    type: "error",
    title: i18n.t("composer:toasts.failedTitle"),
    description: formatQuickReplyError(
      payload.errorMessage,
      i18n.t("composer:errors.sendFailedFallback"),
    ),
  };
}
