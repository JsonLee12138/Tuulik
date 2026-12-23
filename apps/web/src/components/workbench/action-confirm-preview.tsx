import * as React from "react";
import { isDataRecord, isNumber, isString, type DataRecord, type DataValue } from "@/lib/utils";
import type { AccountSummary } from "@/services/transport";

function readStringList(value: DataValue): string[] {
  if (Array.isArray(value)) {
    return value
      .filter((item): item is string => isString(item) && item.trim().length > 0)
      .map((item) => item.trim());
  }

  if (isString(value) && value.trim().length > 0) {
    return value
      .split(/[,;]+/)
      .map((item) => item.trim())
      .filter(Boolean);
  }

  return [];
}

function readFirstString(record: DataRecord, keys: readonly string[]): string {
  for (const key of keys) {
    const val = record[key];

    if (isString(val) && val.trim().length > 0) {
      return val.trim();
    }
  }

  return "";
}

function normalizeActionKind(raw: string): string {
  const trimmed = raw.trim();

  if (trimmed === "send_mail" || trimmed === "sendEmail") {
    return "send_email";
  }

  return trimmed;
}

function formatCleanupActionLabel(raw: string): string {
  switch (raw.trim()) {
    case "trash":
    case "trash_messages":
      return "移入回收站";
    case "expunge":
    case "expunge_messages":
      return "彻底删除";
    case "archive":
    case "archive_messages":
      return "归档";
    case "bulk_cross_category_delete":
      return "批量清理";
    default:
      return raw.trim();
  }
}

export interface ActionConfirmPreviewProps {
  actionKind: string;
  payload: DataRecord | null | undefined;
  accounts?: readonly Pick<AccountSummary, "id" | "email" | "providerId">[];
  selectedAccountId?: string;
  onSelectAccountId?: (accountId: string) => void;
  disabled?: boolean;
}

/**
 * Shared unforgeable structured preview of the real action payload, reused by
 * both `ApprovalConfirmDialog` (unattended MCP approvals) and A2UI
 * `ActionConfirm` cards (inline human confirmation).
 */
export function ActionConfirmPreview({
  actionKind,
  payload,
  accounts = [],
  selectedAccountId,
  onSelectAccountId,
  disabled = false,
}: ActionConfirmPreviewProps) {
  const selectId = React.useId();

  if (!isDataRecord(payload)) {
    return null;
  }

  const kind = normalizeActionKind(
    isString(payload.kind) && payload.kind.trim().length > 0 ? payload.kind : actionKind,
  );

  if (kind === "send_email") {
    const to = readStringList(payload.to);
    const cc = readStringList(payload.cc);
    const bcc = readStringList(payload.bcc);
    const subject = readFirstString(payload, ["subject"]);

    const bodyPreview = readFirstString(payload, [
      "bodyPreview",
      "bodyText",
      "body_text",
      "body",
      "content",
      "text",
    ]);

    const accountEmail = readFirstString(payload, ["accountEmail", "from", "fromEmail"]);
    const accountId = readFirstString(payload, ["accountId", "account_id", "account"]);
    const reason = readFirstString(payload, ["reason"]);

    const resolvedAccountValue =
      selectedAccountId ??
      accounts.find(
        (acc) => acc.id === accountId || acc.email.toLowerCase() === accountEmail.toLowerCase(),
      )?.id ??
      accounts[0]?.id ??
      "";

    const showAccountSelect = accounts.length >= 2 && onSelectAccountId !== undefined;

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2 text-[11px] leading-snug"
      >
        {showAccountSelect ? (
          <div className="flex items-center gap-2">
            <label htmlFor={selectId} className="w-14 shrink-0 font-medium text-muted-foreground">
              发件账号
            </label>
            <select
              id={selectId}
              aria-label="发件账号"
              value={resolvedAccountValue}
              disabled={disabled}
              onChange={(event) => onSelectAccountId(event.target.value)}
              className="h-6 min-w-0 flex-1 rounded border border-input bg-background px-1.5 text-[11px] text-foreground outline-none focus-visible:border-ring focus-visible:ring-1 focus-visible:ring-ring"
            >
              {accounts.map((acc) => (
                <option key={acc.id} value={acc.id}>
                  {acc.email} ({acc.providerId})
                </option>
              ))}
            </select>
          </div>
        ) : accountEmail || accountId ? (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">发件账号</span>
            <span className="min-w-0 flex-1 break-all text-foreground">
              {accountEmail || accountId}
            </span>
          </div>
        ) : null}

        {to.length > 0 && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">收件人</span>
            <span className="min-w-0 flex-1 break-all text-foreground">{to.join(", ")}</span>
          </div>
        )}
        {cc.length > 0 && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">抄送</span>
            <span className="min-w-0 flex-1 break-all text-foreground">{cc.join(", ")}</span>
          </div>
        )}
        {bcc.length > 0 && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">密送</span>
            <span className="min-w-0 flex-1 break-all text-foreground">{bcc.join(", ")}</span>
          </div>
        )}
        {subject && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">主题</span>
            <span className="min-w-0 flex-1 break-words font-medium text-foreground">
              {subject}
            </span>
          </div>
        )}
        {bodyPreview && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">正文</span>
            <p className="line-clamp-4 min-w-0 flex-1 whitespace-pre-wrap break-words text-muted-foreground">
              {bodyPreview}
            </p>
          </div>
        )}
        {reason && (
          <div className="flex gap-2 border-t border-border/50 pt-1">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">原因</span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  if (
    kind === "expunge_messages" ||
    kind === "bulk_cross_category_delete" ||
    kind === "cleanup_confirm" ||
    kind === "trash_messages" ||
    kind === "archive_messages"
  ) {
    const ids = readStringList(payload.messageIds);
    const totalCount = isNumber(payload.totalCount) ? payload.totalCount : ids.length;
    const subAction = readFirstString(payload, ["action"]);
    const actionLabel = formatCleanupActionLabel(subAction || kind);
    const reason = readFirstString(payload, ["reason"]);

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1 rounded-md border border-border/70 bg-background/80 p-2 text-[11px] leading-snug"
      >
        <div className="flex gap-2">
          <span className="w-14 shrink-0 font-medium text-muted-foreground">目标</span>
          <span className="text-foreground">
            {actionLabel ? `${actionLabel} · ` : ""}
            {totalCount} 封邮件
          </span>
        </div>
        {reason && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">原因</span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  if (kind === "classify_messages") {
    const ids = readStringList(payload.messageIds);
    const totalCount = isNumber(payload.totalCount) ? payload.totalCount : ids.length;

    const targetCategory = readFirstString(payload, [
      "categoryName",
      "targetCategoryId",
      "categoryId",
    ]);

    const reason = readFirstString(payload, ["reason"]);

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1 rounded-md border border-border/70 bg-background/80 p-2 text-[11px] leading-snug"
      >
        <div className="flex gap-2">
          <span className="w-14 shrink-0 font-medium text-muted-foreground">目标</span>
          <span className="text-foreground">
            调整分类 · {totalCount} 封邮件
            {targetCategory ? ` → ${targetCategory}` : ""}
          </span>
        </div>
        {reason && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">原因</span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  if (kind === "high_risk_unsubscribe") {
    const fromEmail = readFirstString(payload, ["fromEmail", "sender"]);
    const reason = readFirstString(payload, ["reason"]);

    if (!fromEmail && !reason) {
      return null;
    }

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1 rounded-md border border-border/70 bg-background/80 p-2 text-[11px] leading-snug"
      >
        {fromEmail && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">发件人</span>
            <span className="min-w-0 flex-1 break-all text-foreground">{fromEmail}</span>
          </div>
        )}
        {reason && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">原因</span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  if (kind === "update_category" || kind === "delete_category") {
    const categoryId = readFirstString(payload, ["categoryId"]);
    const name = readFirstString(payload, ["name"]);
    const fallbackId = readFirstString(payload, ["fallbackCategoryId"]);

    if (!categoryId && !name && !fallbackId) {
      return null;
    }

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1 rounded-md border border-border/70 bg-background/80 p-2 text-[11px] leading-snug"
      >
        {(name || categoryId) && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">分类</span>
            <span className="min-w-0 flex-1 break-words text-foreground">{name || categoryId}</span>
          </div>
        )}
        {fallbackId && (
          <div className="flex gap-2">
            <span className="w-14 shrink-0 font-medium text-muted-foreground">回退至</span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{fallbackId}</span>
          </div>
        )}
      </div>
    );
  }

  return null;
}
