import { sanitizeCredentialError } from "@/services/queries/credentials";

export const MAX_QUICK_REPLY_CHARS = 4_000;

const FORBIDDEN_INTERNAL_PATTERN =
  /\b[45]\d{2}\b|(?:smtp|imap|starttls|xoauth2|auth\s+plain|auth\s+login|uidvalidity|idempotency_key|uncertain|local_sent|outbound_replies|smtpscopeinsufficient|smtpuncertain)/i;

const CJK_PATTERN = /[\u4e00-\u9fff]/;

export function countQuickReplyChars(text: string): number {
  return [...text].length;
}

export function formatQuickReplyError(
  raw: unknown,
  fallback = "回复发送失败，请检查草稿后重试",
): string {
  const sanitized = sanitizeCredentialError(raw, undefined, fallback).trim();
  const normalized = sanitized.toLowerCase();

  if (
    normalized.includes("smtpscopeinsufficient") ||
    normalized.includes("scope") ||
    normalized.includes("permission") ||
    sanitized.includes("只读") ||
    sanitized.includes("暂不支持发信") ||
    sanitized.includes("发信权限")
  ) {
    return "当前邮箱授权暂不支持发信，请更新授权或使用应用专用密码";
  }

  if (
    normalized.includes("smtpuncertain") ||
    normalized.includes("uncertain") ||
    sanitized.includes("可能已发出")
  ) {
    return "回复可能已发出，建议核对已发送邮件后再决定是否重发";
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
    return "邮箱身份验证失败，请更新授权或检查应用专用密码";
  }

  if (
    normalized.includes("self") ||
    sanitized.includes("向自己") ||
    sanitized.includes("同一邮箱")
  ) {
    return "不支持向当前发件邮箱自己发送快速回复";
  }

  if (
    normalized.includes("empty") ||
    sanitized.includes("不能为空") ||
    sanitized.includes("请输入回复内容")
  ) {
    return "请输入回复内容";
  }

  if (
    normalized.includes("4000") ||
    normalized.includes("4,000") ||
    sanitized.includes("过长") ||
    sanitized.includes("字以内")
  ) {
    return "回复内容过长，请控制在 4000 字以内";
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
    return "发送连接超时或网络异常，请检查网络后重试";
  }

  if (FORBIDDEN_INTERNAL_PATTERN.test(sanitized)) {
    return fallback;
  }

  return CJK_PATTERN.test(sanitized) ? sanitized : fallback;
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
      title: "快速回复已发送",
      description: recipient ? `已回复至 ${recipient}` : "回复已成功发出",
    };
  }

  if (payload.status === "uncertain") {
    return {
      type: "warning",
      title: "回复状态待确认",
      description: "回复可能已发出，建议核对已发送邮件后再决定是否重发",
    };
  }

  return {
    type: "error",
    title: "快速回复发送失败",
    description: formatQuickReplyError(
      payload.errorMessage,
      "回复发送失败，请检查草稿后重试",
    ),
  };
}
