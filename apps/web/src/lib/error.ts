import { isDataRecord, isString } from "./utils";

const RUST_ERROR_PREFIXES = [
  "invalid input: ",
  "platform adapter error: ",
  "permission denied: ",
  "not found: ",
  "storage error: ",
];

function stripRustErrorPrefix(raw: string): string {
  const trimmed = raw.trim();

  for (const prefix of RUST_ERROR_PREFIXES) {
    if (trimmed.toLowerCase().startsWith(prefix)) {
      return trimmed.slice(prefix.length).trim() || trimmed;
    }
  }

  return trimmed;
}

/**
 * Extracts a human-readable message from `Error` instances, raw Tauri IPC
 * string rejections, or error-shaped objects without swallowing the cause.
 */
export function extractErrorMessage(cause: unknown, fallback: string): string {
  if (cause instanceof Error && cause.message.trim().length > 0) {
    return stripRustErrorPrefix(cause.message);
  }

  if (isString(cause) && cause.trim().length > 0) {
    return stripRustErrorPrefix(cause);
  }

  if (isDataRecord(cause) && isString(cause.message) && cause.message.trim().length > 0) {
    return stripRustErrorPrefix(cause.message);
  }

  return fallback;
}

const MESSAGE_NOT_FOUND_PATTERNS = [
  "not found",
  "not_found",
  "already expunged",
  "未找到邮件",
  "已彻底删除",
  "邮件不存在",
];

/**
 * Returns true when an error indicates the requested message no longer exists
 * (for example after being permanently expunged locally or remotely).
 */
export function isMessageNotFoundError(cause: unknown): boolean {
  let raw = "";

  if (cause instanceof Error) {
    raw = cause.message;
  } else if (isString(cause)) {
    raw = cause;
  } else if (isDataRecord(cause) && isString(cause.message)) {
    raw = cause.message;
  }

  const normalized = raw.trim().toLowerCase();

  if (normalized.length === 0) {
    return false;
  }

  return MESSAGE_NOT_FOUND_PATTERNS.some((pattern) => normalized.includes(pattern));
}
