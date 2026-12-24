import * as React from "react";
import { useTranslation } from "react-i18next";
import { ArrowUpRightIcon, MailIcon } from "lucide-react";
import { formatRelativeTime, getCategoryDotClass, getUrgencyMeta } from "@/lib/format";
import { cn, isDataRecord, isNumber, isString, type DataRecord, type DataValue } from "@/lib/utils";
import type { AccountSummary } from "@/services/transport";

export interface SampleMessageTarget {
  id: string;
  accountId?: string | null;
  folderRole?: string | null;
}

interface HydratedSampleMessage extends SampleMessageTarget {
  subject: string;
  fromName: string | null;
  fromEmail: string;
  receivedAt: string | null;
}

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

function readOptionalNumber(record: DataRecord, keys: readonly string[]): number | null {
  for (const key of keys) {
    const val = record[key];

    if (isNumber(val) && Number.isFinite(val)) {
      return val;
    }
  }

  return null;
}

function readSampleMessages(value: DataValue): HydratedSampleMessage[] {
  if (!Array.isArray(value)) {
    return [];
  }

  const out: HydratedSampleMessage[] = [];

  for (const item of value) {
    if (!isDataRecord(item)) {
      continue;
    }

    const id = readFirstString(item, ["id"]);

    if (!id) {
      continue;
    }

    const accountId = readFirstString(item, ["accountId"]) || null;
    const folderRole = readFirstString(item, ["folderRole"]) || null;
    const subject = readFirstString(item, ["subject"]);
    const fromName = readFirstString(item, ["fromName"]) || null;
    const fromEmail = readFirstString(item, ["fromEmail"]);
    const receivedAt = readFirstString(item, ["receivedAt"]) || null;

    out.push({
      id,
      accountId,
      folderRole,
      subject,
      fromName,
      fromEmail,
      receivedAt,
    });
  }

  return out;
}

function normalizeActionKind(raw: string): string {
  switch (raw.trim()) {
    case "send_mail":
    case "sendEmail":
      return "send_email";
    case "highRiskRuleChange":
      return "high_risk_rule_change";
    case "highRiskUnsubscribe":
      return "high_risk_unsubscribe";
    case "expungeMessages":
      return "expunge_messages";
    case "bulkCrossCategoryDelete":
      return "bulk_cross_category_delete";
    case "updateCategory":
      return "update_category";
    case "deleteCategory":
      return "delete_category";
    default:
      return raw.trim();
  }
}

interface ListIdDisplay {
  label: string;
  address: string | null;
}

function parseListIdDisplay(raw: string): ListIdDisplay {
  const trimmed = raw.trim();
  const match = /^(.+?)\s*<([^>]+)>$/.exec(trimmed);

  if (match) {
    const label = match[1]?.trim() ?? trimmed;
    const address = match[2]?.trim() ?? null;

    return { label: label || address || trimmed, address };
  }

  return { label: trimmed, address: null };
}

function CategoryChip({ name, color }: { name: string; color?: string }) {
  return (
    <span className="inline-flex items-center gap-1.5 font-medium text-foreground">
      {color ? (
        <span
          aria-hidden="true"
          className={cn("size-2 shrink-0 rounded-full", getCategoryDotClass(color))}
        />
      ) : null}
      <span className="break-words">{name}</span>
    </span>
  );
}

function UrgencyPill({ urgency, label }: { urgency: string; label: string }) {
  const meta = getUrgencyMeta(urgency);

  return (
    <span
      className={cn(
        "inline-flex items-center rounded border px-1.5 py-0.5 text-[10px] leading-none font-medium",
        meta.badgeClass,
      )}
    >
      {label}
    </span>
  );
}

interface SampleMessagesListProps {
  samples: readonly HydratedSampleMessage[];
  totalCount: number;
  label: string;
  onOpenMessage?: (sample: SampleMessageTarget) => void;
}

function SampleMessagesList({
  samples,
  totalCount,
  label,
  onOpenMessage,
}: SampleMessagesListProps) {
  const { t } = useTranslation("dialogs");

  if (samples.length === 0) {
    return null;
  }

  const noSubject = t("approvalsSheet.preview.noSubject", { defaultValue: "(无主题)" });
  const effectiveTotal = Math.max(totalCount, samples.length);

  return (
    <div className="space-y-1.5 border-t border-border/50 pt-2">
      <div className="flex items-center justify-between gap-2 text-[11px] text-muted-foreground">
        <span className="font-medium">
          {label}（{effectiveTotal}）
        </span>
        {effectiveTotal > samples.length && (
          <span className="tabular-nums">
            {t("approvalsSheet.preview.samplesMore", {
              defaultValue: "展示前 {{shown}} / 共 {{total}} 封",
              shown: samples.length,
              total: effectiveTotal,
            })}
          </span>
        )}
      </div>
      <ul className="space-y-1">
        {samples.map((sample) => {
          const subjectText = sample.subject || noSubject;
          const senderText = sample.fromName || sample.fromEmail;
          const relTime = sample.receivedAt ? formatRelativeTime(sample.receivedAt) : "";

          const rowContent = (
            <>
              <MailIcon
                aria-hidden="true"
                className="mt-0.5 size-3 shrink-0 text-muted-foreground/80"
              />
              <div className="min-w-0 flex-1">
                <p className="truncate font-medium text-foreground">{subjectText}</p>
                <p className="flex min-w-0 items-center gap-1.5 text-[10px] text-muted-foreground">
                  {senderText && <span className="truncate">{senderText}</span>}
                  {senderText && relTime && <span aria-hidden="true">·</span>}
                  {relTime && <span className="shrink-0 tabular-nums">{relTime}</span>}
                </p>
              </div>
              {onOpenMessage && (
                <ArrowUpRightIcon
                  aria-hidden="true"
                  className="mt-0.5 size-3.5 shrink-0 text-muted-foreground/70 transition-transform group-hover:translate-x-0.5 group-hover:-translate-y-0.5 group-hover:text-foreground"
                />
              )}
            </>
          );

          if (onOpenMessage) {
            return (
              <li key={sample.id}>
                <button
                  type="button"
                  aria-label={t("approvalsSheet.preview.openSampleAria", {
                    defaultValue: "查看样本邮件：{{subject}}",
                    subject: subjectText,
                  })}
                  onClick={() =>
                    onOpenMessage({
                      id: sample.id,
                      accountId: sample.accountId,
                      folderRole: sample.folderRole,
                    })
                  }
                  className="group flex w-full items-start gap-2 rounded-md border border-border/60 bg-background/90 px-2 py-1.5 text-left transition-colors hover:border-border hover:bg-muted/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                >
                  {rowContent}
                </button>
              </li>
            );
          }

          return (
            <li
              key={sample.id}
              className="flex items-start gap-2 rounded-md border border-border/50 bg-background/70 px-2 py-1.5"
            >
              {rowContent}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

export interface ActionConfirmPreviewProps {
  actionKind: string;
  payload: DataRecord | null | undefined;
  accounts?: readonly Pick<AccountSummary, "id" | "email" | "providerId">[];
  selectedAccountId?: string;
  onSelectAccountId?: (accountId: string) => void;
  onOpenMessage?: (sample: SampleMessageTarget) => void;
  disabled?: boolean;
}

/**
 * Shared unforgeable structured preview of the real action payload, reused by
 * both `ApprovalConfirmDialog` / `ApprovalReviewView` and A2UI `ActionConfirm`
 * cards (inline human confirmation).
 */
export function ActionConfirmPreview({
  actionKind,
  payload,
  accounts = [],
  selectedAccountId,
  onSelectAccountId,
  onOpenMessage,
  disabled = false,
}: ActionConfirmPreviewProps) {
  const { t } = useTranslation("dialogs");
  const selectId = React.useId();

  if (!isDataRecord(payload)) {
    return null;
  }

  const kind = normalizeActionKind(
    isString(payload.kind) && payload.kind.trim().length > 0 ? payload.kind : actionKind,
  );

  const getUrgencyLabel = (urgency: string): string => {
    switch (urgency.trim()) {
      case "instant":
        return t("approvalsSheet.preview.urgencyLabels.instant", { defaultValue: "即时通知" });
      case "digest":
        return t("approvalsSheet.preview.urgencyLabels.digest", { defaultValue: "合并摘要" });
      case "silent":
        return t("approvalsSheet.preview.urgencyLabels.silent", { defaultValue: "静默归档" });
      default:
        return urgency.trim();
    }
  };

  const getMatchTypeLabel = (matchType: string): string => {
    switch (matchType.trim()) {
      case "list_id":
      case "listId":
        return t("approvalsSheet.preview.matchTypes.list_id", { defaultValue: "邮件列表" });
      case "sender":
        return t("approvalsSheet.preview.matchTypes.sender", { defaultValue: "发件人" });
      case "domain":
        return t("approvalsSheet.preview.matchTypes.domain", { defaultValue: "发件域名" });
      case "subject_pattern":
      case "subjectPattern":
        return t("approvalsSheet.preview.matchTypes.subject_pattern", {
          defaultValue: "主题模板",
        });
      case "subject_keyword":
      case "subjectKeyword":
        return t("approvalsSheet.preview.matchTypes.subject_keyword", {
          defaultValue: "主题关键词",
        });
      case "header":
        return t("approvalsSheet.preview.matchTypes.header", { defaultValue: "邮件头" });
      default:
        return matchType.trim();
    }
  };

  const getCleanupActionLabel = (raw: string): string => {
    switch (raw.trim()) {
      case "trash":
      case "trash_messages":
        return t("approvalsSheet.preview.cleanupActions.trash", { defaultValue: "移入回收站" });
      case "expunge":
      case "expunge_messages":
        return t("approvalsSheet.preview.cleanupActions.expunge", { defaultValue: "彻底删除" });
      case "archive":
      case "archive_messages":
        return t("approvalsSheet.preview.cleanupActions.archive", { defaultValue: "归档" });
      case "bulk_cross_category_delete":
        return t("approvalsSheet.preview.cleanupActions.bulkCrossCategoryDelete", {
          defaultValue: "批量清理",
        });
      default:
        return raw.trim();
    }
  };

  const getRiskReasonText = (code: string): string => {
    switch (code) {
      case "demoteFailingRule":
        return t("approvalsSheet.preview.riskReasons.demoteFailingRule", {
          defaultValue: "该规则近期被多次人工纠偏，停用后将恢复智能分流",
        });
      case "dormantSilence":
        return t("approvalsSheet.preview.riskReasons.dormantSilence", {
          defaultValue: "近 30 天几乎未打开或频繁忽略，设为静默可减少打扰",
        });
      case "urgencyInstant":
        return t("approvalsSheet.preview.riskReasons.urgencyInstant", {
          defaultValue: "设为「即时通知」会立即推送系统提醒，需人工确认",
        });
      case "downgradeVerification":
        return t("approvalsSheet.preview.riskReasons.downgradeVerification", {
          defaultValue: "涉及验证码/安全提醒分类降级，需人工确认以防漏看",
        });
      case "downgradeFromInstant":
        return t("approvalsSheet.preview.riskReasons.downgradeFromInstant", {
          defaultValue: "将原本「即时通知」的规则调低提醒级别，需人工确认",
        });
      case "silenceNonSilentCategory":
        return t("approvalsSheet.preview.riskReasons.silenceNonSilentCategory", {
          defaultValue: "该分类默认会提醒，但此规则设为「静默归档」，需人工确认",
        });
      case "senderOrDomainRule":
        return t("approvalsSheet.preview.riskReasons.senderOrDomainRule", {
          defaultValue: "发件人或域名级规则影响范围较大，需人工确认以防误判",
        });
      default:
        return t("approvalsSheet.preview.riskReasons.ruleReview", {
          defaultValue: "此规则变更影响后续自动分流，需人工确认后生效",
        });
    }
  };

  if (kind === "high_risk_rule_change") {
    const proposalType = readFirstString(payload, ["proposalType"]) || "add_l0";
    const matchType = readFirstString(payload, ["matchType"]);
    const matchValue = readFirstString(payload, ["matchValue"]);
    const accountScopeEmail = readFirstString(payload, ["accountScopeEmail", "accountScope"]);
    const targetCategoryName = readFirstString(payload, ["targetCategoryName", "targetCategoryId"]);
    const targetCategoryColor = readFirstString(payload, ["targetCategoryColor"]) || undefined;
    const targetCategoryDefaultUrgency = readFirstString(payload, ["targetCategoryDefaultUrgency"]);
    const targetUrgency = readFirstString(payload, ["targetUrgency"]);
    const replacesExistingRule = payload.replacesExistingRule === true;
    const existingRuleCategoryName = readFirstString(payload, ["existingRuleCategoryName"]);
    const existingRuleUrgency = readFirstString(payload, ["existingRuleUrgency"]);
    const riskReasonCode = readFirstString(payload, ["riskReasonCode"]);
    const ruleHitCount = readOptionalNumber(payload, ["ruleHitCount"]);
    const ruleCorrectionCount = readOptionalNumber(payload, ["ruleCorrectionCount"]);
    const samples = readSampleMessages(payload.sampleMessages);
    const sampleTotalCount = readOptionalNumber(payload, ["sampleTotalCount"]) ?? samples.length;

    const listIdDisplay =
      (matchType === "list_id" || matchType === "listId") && matchValue
        ? parseListIdDisplay(matchValue)
        : null;

    const showUrgencyDiff =
      proposalType !== "demote_l0" &&
      Boolean(targetCategoryDefaultUrgency) &&
      Boolean(targetUrgency) &&
      targetCategoryDefaultUrgency !== targetUrgency;

    const errorRatePct =
      ruleHitCount !== null && ruleCorrectionCount !== null && ruleHitCount > 0
        ? Math.round((ruleCorrectionCount / ruleHitCount) * 100)
        : null;

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-2 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        {(matchType || matchValue) && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.matchLabel", { defaultValue: "匹配条件" })}
            </span>
            <div className="min-w-0 flex-1 space-y-1">
              <div className="flex flex-wrap items-center gap-1.5">
                {matchType && (
                  <span className="inline-flex items-center rounded border border-border bg-muted/60 px-1.5 py-0.5 text-[10px] leading-none font-medium text-foreground">
                    {getMatchTypeLabel(matchType)}
                  </span>
                )}
                {listIdDisplay ? (
                  <span className="break-all font-medium text-foreground">
                    {listIdDisplay.label}
                  </span>
                ) : (
                  matchValue && (
                    <span className="break-all font-medium text-foreground">{matchValue}</span>
                  )
                )}
              </div>
              {listIdDisplay?.address && (
                <p className="break-all font-mono text-[10px] text-muted-foreground">
                  {listIdDisplay.address}
                </p>
              )}
              <p className="text-[10px] text-muted-foreground">
                {accountScopeEmail
                  ? t("approvalsSheet.preview.accountScopeOnly", {
                      defaultValue: "生效账号：{{email}}",
                      email: accountScopeEmail,
                    })
                  : t("approvalsSheet.preview.allAccounts", { defaultValue: "生效范围：全部账号" })}
              </p>
            </div>
          </div>
        )}

        <div className="flex gap-2">
          <span className="w-16 shrink-0 font-medium text-muted-foreground">
            {t("approvalsSheet.preview.effectLabel", { defaultValue: "生效效果" })}
          </span>
          <div className="min-w-0 flex-1 space-y-1">
            {proposalType === "demote_l0" ? (
              <>
                <div className="flex flex-wrap items-center gap-1.5 text-foreground">
                  <span className="font-medium">
                    {t("approvalsSheet.preview.disableRuleAction", {
                      defaultValue: "停用现有规则",
                    })}
                  </span>
                  {targetCategoryName && (
                    <>
                      <span className="text-muted-foreground">→</span>
                      <CategoryChip name={targetCategoryName} color={targetCategoryColor} />
                    </>
                  )}
                  {targetUrgency && (
                    <UrgencyPill urgency={targetUrgency} label={getUrgencyLabel(targetUrgency)} />
                  )}
                </div>
                {ruleHitCount !== null && ruleCorrectionCount !== null && (
                  <p className="text-[10px] text-muted-foreground tabular-nums">
                    {t("approvalsSheet.preview.ruleStats", {
                      defaultValue: "累计命中 {{hits}} 次 · 人工纠偏 {{corrections}} 次{{rate}}",
                      hits: ruleHitCount,
                      corrections: ruleCorrectionCount,
                      rate: errorRatePct !== null ? `（误判率 ${errorRatePct}%）` : "",
                    })}
                  </p>
                )}
              </>
            ) : (
              <>
                <div className="flex flex-wrap items-center gap-1.5 text-foreground">
                  {targetCategoryName && (
                    <CategoryChip name={targetCategoryName} color={targetCategoryColor} />
                  )}
                  {targetUrgency && (
                    <UrgencyPill urgency={targetUrgency} label={getUrgencyLabel(targetUrgency)} />
                  )}
                  <span className="text-[10px] text-muted-foreground">
                    {t("approvalsSheet.preview.futureMailOnly", {
                      defaultValue: "仅对未来新邮件生效",
                    })}
                  </span>
                </div>
                {showUrgencyDiff && (
                  <p className="text-[10px] text-muted-foreground">
                    {t("approvalsSheet.preview.urgencyDiff", {
                      defaultValue: "分类默认为「{{defaultUrg}}」，此规则将覆盖为「{{targetUrg}}」",
                      defaultUrg: getUrgencyLabel(targetCategoryDefaultUrgency),
                      targetUrg: getUrgencyLabel(targetUrgency),
                    })}
                  </p>
                )}
                {replacesExistingRule && (
                  <p className="text-[10px] text-amber-700 dark:text-amber-300">
                    {existingRuleCategoryName
                      ? t("approvalsSheet.preview.replacesRuleDetail", {
                          defaultValue: "将替换现有规则（原：{{cat}}{{urg}}）",
                          cat: existingRuleCategoryName,
                          urg: existingRuleUrgency
                            ? ` · ${getUrgencyLabel(existingRuleUrgency)}`
                            : "",
                        })
                      : t("approvalsSheet.preview.replacesRule", {
                          defaultValue: "将替换该匹配条件下的现有规则",
                        })}
                  </p>
                )}
              </>
            )}
          </div>
        </div>

        <div className="flex gap-2">
          <span className="w-16 shrink-0 font-medium text-muted-foreground">
            {t("approvalsSheet.preview.whyReviewLabel", { defaultValue: "需确认" })}
          </span>
          <span className="min-w-0 flex-1 break-words text-muted-foreground">
            {getRiskReasonText(riskReasonCode)}
          </span>
        </div>

        <SampleMessagesList
          samples={samples}
          totalCount={sampleTotalCount}
          label={t("approvalsSheet.preview.samplesLabel", { defaultValue: "依据样本邮件" })}
          onOpenMessage={onOpenMessage}
        />
      </div>
    );
  }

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
        className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        {showAccountSelect ? (
          <div className="flex items-center gap-2">
            <label htmlFor={selectId} className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.fromAccountLabel", { defaultValue: "发件账号" })}
            </label>
            <select
              id={selectId}
              aria-label={t("approvalsSheet.preview.fromAccountLabel", {
                defaultValue: "发件账号",
              })}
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
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.fromAccountLabel", { defaultValue: "发件账号" })}
            </span>
            <span className="min-w-0 flex-1 break-all text-foreground">
              {accountEmail || accountId}
            </span>
          </div>
        ) : null}

        {to.length > 0 && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.toLabel", { defaultValue: "收件人" })}
            </span>
            <span className="min-w-0 flex-1 break-all text-foreground">{to.join(", ")}</span>
          </div>
        )}
        {cc.length > 0 && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.ccLabel", { defaultValue: "抄送" })}
            </span>
            <span className="min-w-0 flex-1 break-all text-foreground">{cc.join(", ")}</span>
          </div>
        )}
        {bcc.length > 0 && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.bccLabel", { defaultValue: "密送" })}
            </span>
            <span className="min-w-0 flex-1 break-all text-foreground">{bcc.join(", ")}</span>
          </div>
        )}
        {subject && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.subjectLabel", { defaultValue: "主题" })}
            </span>
            <span className="min-w-0 flex-1 break-words font-medium text-foreground">
              {subject}
            </span>
          </div>
        )}
        {bodyPreview && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.bodyLabel", { defaultValue: "正文" })}
            </span>
            <p className="line-clamp-4 min-w-0 flex-1 whitespace-pre-wrap break-words text-muted-foreground">
              {bodyPreview}
            </p>
          </div>
        )}
        {reason && (
          <div className="flex gap-2 border-t border-border/50 pt-1">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.reasonLabel", { defaultValue: "原因" })}
            </span>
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
    const actionLabel = getCleanupActionLabel(subAction || kind);
    const reason = readFirstString(payload, ["reason"]);
    const samples = readSampleMessages(payload.sampleMessages);

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        <div className="flex gap-2">
          <span className="w-16 shrink-0 font-medium text-muted-foreground">
            {t("approvalsSheet.preview.targetLabel", { defaultValue: "目标" })}
          </span>
          <span className="text-foreground tabular-nums">
            {actionLabel ? `${actionLabel} · ` : ""}
            {totalCount} 封邮件
          </span>
        </div>
        {reason && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.reasonLabel", { defaultValue: "原因" })}
            </span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
        <SampleMessagesList
          samples={samples}
          totalCount={totalCount}
          label={t("approvalsSheet.preview.samplesCount", { defaultValue: "涉及邮件预览" })}
          onOpenMessage={onOpenMessage}
        />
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
        className="space-y-1 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        <div className="flex gap-2">
          <span className="w-16 shrink-0 font-medium text-muted-foreground">
            {t("approvalsSheet.preview.targetLabel", { defaultValue: "目标" })}
          </span>
          <span className="text-foreground">
            调整分类 · {totalCount} 封邮件
            {targetCategory ? ` → ${targetCategory}` : ""}
          </span>
        </div>
        {reason && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.reasonLabel", { defaultValue: "原因" })}
            </span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  if (kind === "high_risk_unsubscribe") {
    const fromEmail = readFirstString(payload, [
      "fromEmail",
      "senderEmail",
      "sender",
      "matchValue",
    ]);

    const proposalType = readFirstString(payload, ["proposalType"]);
    const targetCategoryName = readFirstString(payload, ["targetCategoryName", "targetCategoryId"]);
    const targetCategoryColor = readFirstString(payload, ["targetCategoryColor"]) || undefined;
    const reason = readFirstString(payload, ["reason"]);
    const samples = readSampleMessages(payload.sampleMessages);
    const sampleTotalCount = readOptionalNumber(payload, ["sampleTotalCount"]) ?? samples.length;

    if (!fromEmail && !reason && samples.length === 0) {
      return null;
    }

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        {fromEmail && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.senderLabel", { defaultValue: "发件人" })}
            </span>
            <span className="min-w-0 flex-1 break-all font-medium text-foreground">
              {fromEmail}
            </span>
          </div>
        )}
        {proposalType === "suggest_unsub" && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.effectLabel", { defaultValue: "生效效果" })}
            </span>
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5 text-muted-foreground">
              <span>
                {t("approvalsSheet.preview.silenceRuleAction", {
                  defaultValue: "为该发件人启用静默归档规则",
                })}
              </span>
              {targetCategoryName && (
                <CategoryChip name={targetCategoryName} color={targetCategoryColor} />
              )}
            </div>
          </div>
        )}
        {reason && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.reasonLabel", { defaultValue: "原因" })}
            </span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
        <SampleMessagesList
          samples={samples}
          totalCount={sampleTotalCount}
          label={t("approvalsSheet.preview.samplesLabel", { defaultValue: "依据样本邮件" })}
          onOpenMessage={onOpenMessage}
        />
      </div>
    );
  }

  if (kind === "update_category" || kind === "delete_category") {
    const categoryId = readFirstString(payload, ["categoryId"]);
    const currentCategoryName = readFirstString(payload, ["currentCategoryName"]);
    const currentCategoryColor = readFirstString(payload, ["currentCategoryColor"]) || undefined;
    const currentDefaultUrgency = readFirstString(payload, ["currentDefaultUrgency"]);
    const newName = readFirstString(payload, ["name"]);

    const fallbackCategoryName = readFirstString(payload, [
      "fallbackCategoryName",
      "fallbackCategoryId",
    ]);

    const fallbackCategoryColor = readFirstString(payload, ["fallbackCategoryColor"]) || undefined;
    const newDefaultUrgency = readFirstString(payload, ["newDefaultUrgency"]);
    const newDescriptionPrompt = readFirstString(payload, ["newDescriptionPrompt"]);
    const affectedMessageCount = readOptionalNumber(payload, ["affectedMessageCount"]);
    const reason = readFirstString(payload, ["reason"]);

    const displayName = currentCategoryName || newName || categoryId;

    if (!displayName && !fallbackCategoryName) {
      return null;
    }

    const hasRename =
      kind === "update_category" &&
      Boolean(currentCategoryName) &&
      Boolean(newName) &&
      currentCategoryName !== newName;

    const hasUrgencyChange =
      kind === "update_category" &&
      Boolean(newDefaultUrgency) &&
      newDefaultUrgency !== currentDefaultUrgency;

    return (
      <div
        data-testid="action-confirm-preview"
        className="space-y-1.5 rounded-md border border-border/70 bg-background/80 p-2.5 text-[11px] leading-snug"
      >
        {displayName && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.categoryLabel", { defaultValue: "分类" })}
            </span>
            <div className="min-w-0 flex-1">
              <CategoryChip name={displayName} color={currentCategoryColor} />
            </div>
          </div>
        )}
        {kind === "delete_category" && (fallbackCategoryName || affectedMessageCount !== null) && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.fallbackLabel", { defaultValue: "迁移去向" })}
            </span>
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5 text-muted-foreground">
              {affectedMessageCount !== null && (
                <span className="tabular-nums">
                  {t("approvalsSheet.preview.fallbackMigration", {
                    defaultValue: "原分类下 {{count}} 封邮件将迁至",
                    count: affectedMessageCount,
                  })}
                </span>
              )}
              {fallbackCategoryName && (
                <CategoryChip name={fallbackCategoryName} color={fallbackCategoryColor} />
              )}
            </div>
          </div>
        )}
        {kind === "update_category" && (hasRename || hasUrgencyChange || newDescriptionPrompt) && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.changesLabel", { defaultValue: "变更内容" })}
            </span>
            <div className="min-w-0 flex-1 space-y-1 text-muted-foreground">
              {hasRename && (
                <p className="break-words text-foreground">
                  {t("approvalsSheet.preview.renameChange", {
                    defaultValue: "名称：{{from}} → {{to}}",
                    from: currentCategoryName,
                    to: newName,
                  })}
                </p>
              )}
              {hasUrgencyChange && (
                <p className="flex flex-wrap items-center gap-1.5 text-foreground">
                  <span>
                    {t("approvalsSheet.preview.urgencyChange", { defaultValue: "提醒级别：" })}
                  </span>
                  {currentDefaultUrgency && (
                    <>
                      <UrgencyPill
                        urgency={currentDefaultUrgency}
                        label={getUrgencyLabel(currentDefaultUrgency)}
                      />
                      <span className="text-muted-foreground">→</span>
                    </>
                  )}
                  <UrgencyPill
                    urgency={newDefaultUrgency}
                    label={getUrgencyLabel(newDefaultUrgency)}
                  />
                </p>
              )}
              {newDescriptionPrompt && (
                <p className="line-clamp-2 break-words">
                  {t("approvalsSheet.preview.promptChange", {
                    defaultValue: "分流说明：{{prompt}}",
                    prompt: newDescriptionPrompt,
                  })}
                </p>
              )}
            </div>
          </div>
        )}
        {reason && (
          <div className="flex gap-2">
            <span className="w-16 shrink-0 font-medium text-muted-foreground">
              {t("approvalsSheet.preview.reasonLabel", { defaultValue: "原因" })}
            </span>
            <span className="min-w-0 flex-1 break-words text-muted-foreground">{reason}</span>
          </div>
        )}
      </div>
    );
  }

  return null;
}
