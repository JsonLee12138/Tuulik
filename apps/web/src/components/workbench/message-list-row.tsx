import { memo, useMemo, type CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import {
  AlertTriangleIcon,
  ArchiveIcon,
  MailIcon,
  MailOpenIcon,
  PaperclipIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
  StarIcon,
  TagIcon,
  Trash2Icon,
  Undo2Icon,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  formatRelativeTime,
  formatSenderName,
  getCategoryDotClass,
  getUrgencyMeta,
  resolveEffectiveMessageFolder,
} from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { cn } from "@/lib/utils";
import type {
  CategorySummary,
  FolderFilterRole,
  MessageSummary,
} from "@/services/transport";
import { MarkTriagePopover } from "./mark-triage-popover";

const OVERLAY_ACTION_BUTTON_CLASS =
  "relative z-10 pointer-events-none group-hover:pointer-events-auto group-focus-within:pointer-events-auto focus-within:pointer-events-auto";

export interface MessageListRowProps {
  message: MessageSummary;
  activeFolder: FolderFilterRole;
  isSelected: boolean;
  isChecked: boolean;
  forceShowCheckbox: boolean;
  categoryMeta: CategorySummary | undefined;
  categoryList: CategorySummary[];
  onSelectMessage: (message: MessageSummary) => void;
  onToggleMessageSelection: (messageId: string, checked: boolean) => void;
  onToggleMessageRead: (messageId: string, nextIsRead: boolean) => void;
  onToggleStar?: (messageIds: string[], nextStarred: boolean) => void;
  onArchiveMessages?: (messageIds: string[]) => void;
  onTrashMessages?: (messageIds: string[]) => void;
  onReportSpam?: (messageIds: string[]) => void;
  onRestoreMessages?: (messageIds: string[], fromFolder: FolderFilterRole) => void;
  onMarkNotSpam?: (messageIds: string[]) => void;
  onExpungeMessage?: (message: MessageSummary) => void;
  offsetY?: number;
  style?: CSSProperties;
  dataIndex?: number;
  measureRef?: (node: HTMLLIElement | null) => void;
}

export const MessageListRow = memo(function MessageListRow({
  message,
  activeFolder,
  isSelected,
  isChecked,
  forceShowCheckbox,
  categoryMeta,
  categoryList,
  onSelectMessage,
  onToggleMessageSelection,
  onToggleMessageRead,
  onToggleStar,
  onArchiveMessages,
  onTrashMessages,
  onReportSpam,
  onRestoreMessages,
  onMarkNotSpam,
  onExpungeMessage,
  offsetY,
  style,
  dataIndex,
  measureRef,
}: MessageListRowProps) {
  const { t } = useTranslation("list");
  const isUnread = !message.isRead;
  const urgency = getUrgencyMeta(message.urgency);
  const effectiveFolder = resolveEffectiveMessageFolder(
    message.folderRole,
    activeFolder,
  );
  const rowStyle = useMemo<CSSProperties | undefined>(() => {
    if (offsetY === undefined) {
      return style;
    }
    return {
      position: "absolute",
      top: 0,
      left: 0,
      width: "100%",
      transform: `translateY(${offsetY}px)`,
      ...style,
    };
  }, [offsetY, style]);

  return (
    <li
      ref={measureRef}
      data-index={dataIndex}
      style={rowStyle}
      className={cn(
        "group relative flex items-start gap-2 border-b border-border/70 px-3 py-2.5 transition-colors",
        isSelected ? "bg-accent text-accent-foreground" : "hover:bg-muted/50",
      )}
    >
      <div
        className={cn(
          "pt-0.5 transition-opacity",
          forceShowCheckbox || isChecked
            ? "opacity-100"
            : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100",
        )}
      >
        <Checkbox
          checked={isChecked}
          onCheckedChange={(checked) =>
            onToggleMessageSelection(message.id, Boolean(checked))
          }
          aria-label={t("row.selectMessage", { subject: message.subject })}
        />
      </div>

      <button
        type="button"
        data-message-item-button="true"
        data-message-id={message.id}
        aria-current={isSelected ? "true" : undefined}
        onClick={() => onSelectMessage(message)}
        className="flex min-w-0 flex-1 flex-col gap-1 rounded-sm text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <div className="flex w-full items-center justify-between gap-2">
          <span className="flex min-w-0 items-center gap-1.5">
            {isUnread && (
              <span
                aria-label={t("row.unread")}
                className="size-1.5 shrink-0 rounded-full bg-foreground"
              />
            )}
            <span
              className={cn(
                "truncate text-xs",
                isUnread ? "font-semibold text-foreground" : "font-medium text-foreground/80",
              )}
            >
              {formatSenderName(message.fromName, message.fromEmail)}
            </span>
            {message.isStarred && (
              <StarIcon
                aria-hidden="true"
                className="size-3 shrink-0 fill-amber-400 text-amber-500"
              />
            )}
            {message.hasAttachments && (
              <PaperclipIcon
                aria-label={t("row.hasAttachments")}
                className="size-3 shrink-0 text-muted-foreground"
              />
            )}
          </span>
          <time
            dateTime={message.receivedAt}
            className="shrink-0 text-[11px] tabular-nums text-muted-foreground"
          >
            {formatRelativeTime(message.receivedAt)}
          </time>
        </div>

        <p
          className={cn(
            "truncate text-[13px] leading-snug",
            isUnread ? "font-medium text-foreground" : "font-normal text-foreground/80",
          )}
        >
          {message.subject}
        </p>

        <p className="line-clamp-1 text-xs text-muted-foreground">{message.snippet}</p>

        <div className="mt-0.5 flex flex-wrap items-center gap-1.5">
          <span className="inline-flex items-center gap-1 text-[11px] text-muted-foreground">
            <span
              aria-hidden="true"
              className={cn(
                "size-1.5 rounded-full",
                getCategoryDotClass(categoryMeta?.colorToken ?? "slate"),
              )}
            />
            {getLocalizedCategoryName(
              categoryMeta?.id ?? message.categoryId,
              categoryMeta?.name,
            )}
          </span>
          <Badge
            variant="outline"
            className={cn(
              "h-4 rounded-sm px-1 text-[10px] font-medium leading-none",
              urgency.badgeClass,
            )}
          >
            {urgency.shortLabel}
          </Badge>
        </div>
      </button>

      <div
        data-testid="message-row-actions-container"
        className="relative z-10 flex shrink-0 items-center gap-0.5 pt-0.5"
      >
        <div
          data-testid="message-row-actions-overlay"
          className={cn(
            "pointer-events-none absolute inset-y-0 right-full z-10 flex items-center gap-0.5 pt-0.5 pr-0.5 pl-8 opacity-0 transition-opacity duration-150",
            "group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100",
          )}
        >
          {onToggleStar && (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              data-row-action="toggle-star"
              aria-pressed={message.isStarred}
              aria-label={
                message.isStarred
                  ? t("row.unstar", { subject: message.subject })
                  : t("row.star", { subject: message.subject })
              }
              title={
                message.isStarred
                  ? t("row.unstarShortcut")
                  : t("row.starShortcut")
              }
              onClick={(event) => {
                event.stopPropagation();
                onToggleStar([message.id], !message.isStarred);
              }}
              className={cn(
                OVERLAY_ACTION_BUTTON_CLASS,
                message.isStarred
                  ? "text-amber-500 hover:text-amber-600"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              <StarIcon
                className={cn(
                  "size-3.5",
                  message.isStarred && "fill-amber-400 text-amber-500",
                )}
                aria-hidden="true"
              />
            </Button>
          )}

          {effectiveFolder !== "archive" &&
            effectiveFolder !== "trash" &&
            effectiveFolder !== "spam" &&
            onArchiveMessages && (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                data-row-action="archive"
                aria-label={t("row.archive", { subject: message.subject })}
                title={t("row.archiveShortcut")}
                onClick={(event) => {
                  event.stopPropagation();
                  onArchiveMessages([message.id]);
                }}
                className={cn(
                  OVERLAY_ACTION_BUTTON_CLASS,
                  "text-muted-foreground hover:text-foreground",
                )}
              >
                <ArchiveIcon className="size-3.5" aria-hidden="true" />
              </Button>
            )}

          {(effectiveFolder === "archive" || effectiveFolder === "trash") &&
            onRestoreMessages && (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                data-row-action="restore"
                aria-label={
                  effectiveFolder === "archive"
                    ? t("row.unarchive", { subject: message.subject })
                    : t("row.restoreToInbox", { subject: message.subject })
                }
                title={
                  effectiveFolder === "archive"
                    ? t("row.unarchiveLabel")
                    : t("row.restoreToInboxLabel")
                }
                onClick={(event) => {
                  event.stopPropagation();
                  onRestoreMessages([message.id], effectiveFolder);
                }}
                className={cn(
                  OVERLAY_ACTION_BUTTON_CLASS,
                  "text-muted-foreground hover:text-foreground",
                )}
              >
                <Undo2Icon className="size-3.5" aria-hidden="true" />
              </Button>
            )}

          {effectiveFolder === "spam" && onMarkNotSpam && (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              data-row-action="not-spam"
              aria-label={t("row.notSpam", { subject: message.subject })}
              title={t("row.notSpamLabel")}
              onClick={(event) => {
                event.stopPropagation();
                onMarkNotSpam([message.id]);
              }}
              className={cn(
                OVERLAY_ACTION_BUTTON_CLASS,
                "text-muted-foreground hover:text-foreground",
              )}
            >
              <ShieldCheckIcon className="size-3.5" aria-hidden="true" />
            </Button>
          )}

          {effectiveFolder !== "spam" &&
            effectiveFolder !== "trash" &&
            onReportSpam && (
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                data-row-action="report-spam"
                aria-label={t("row.reportSpam", { subject: message.subject })}
                title={t("row.reportSpamShortcut")}
                onClick={(event) => {
                  event.stopPropagation();
                  onReportSpam([message.id]);
                }}
                className={cn(
                  OVERLAY_ACTION_BUTTON_CLASS,
                  "text-muted-foreground hover:text-foreground",
                )}
              >
                <AlertTriangleIcon className="size-3.5" aria-hidden="true" />
              </Button>
            )}

          {effectiveFolder !== "trash" && onTrashMessages && (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              data-row-action="trash"
              aria-label={t("row.trash", { subject: message.subject })}
              title={t("row.trashShortcut")}
              onClick={(event) => {
                event.stopPropagation();
                onTrashMessages([message.id]);
              }}
              className={cn(
                OVERLAY_ACTION_BUTTON_CLASS,
                "text-muted-foreground hover:text-destructive",
              )}
            >
              <Trash2Icon className="size-3.5" aria-hidden="true" />
            </Button>
          )}

          {effectiveFolder === "trash" && onExpungeMessage && (
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              data-row-action="expunge"
              aria-label={t("row.expunge", { subject: message.subject })}
              title={t("row.expungeLabel")}
              onClick={(event) => {
                event.stopPropagation();
                onExpungeMessage(message);
              }}
              className={cn(
                OVERLAY_ACTION_BUTTON_CLASS,
                "text-destructive/80 hover:text-destructive",
              )}
            >
              <ShieldAlertIcon className="size-3.5" aria-hidden="true" />
            </Button>
          )}
        </div>

        <MarkTriagePopover
          message={{
            id: message.id,
            subject: message.subject,
            fromName: message.fromName,
            fromEmail: message.fromEmail,
            categoryId: message.categoryId,
            urgency: message.urgency,
          }}
          categories={categoryList}
          align="end"
          trigger={
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              data-row-action="mark-triage"
              aria-label={t("row.markTriage", { subject: message.subject })}
              title={t("row.markTriageLabel")}
              onClick={(event) => event.stopPropagation()}
              className="relative z-10 text-muted-foreground opacity-70 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
            >
              <TagIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          data-row-action="toggle-read"
          aria-label={
            message.isRead
              ? t("row.markUnread", { subject: message.subject })
              : t("row.markRead", { subject: message.subject })
          }
          title={
            message.isRead ? t("row.markUnreadLabel") : t("row.markReadLabel")
          }
          onClick={(event) => {
            event.stopPropagation();
            onToggleMessageRead(message.id, !message.isRead);
          }}
          className="relative z-10 text-muted-foreground opacity-70 transition-opacity hover:text-foreground focus-visible:opacity-100 group-hover:opacity-100 group-focus-within:opacity-100"
        >
          {message.isRead ? (
            <MailIcon className="size-3.5" aria-hidden="true" />
          ) : (
            <MailOpenIcon className="size-3.5" aria-hidden="true" />
          )}
        </Button>
      </div>

      <span
        aria-hidden="true"
        data-testid="message-row-actions-backdrop"
        className={cn(
          "pointer-events-none absolute inset-y-0 right-0 z-[5] w-56 opacity-0 backdrop-blur-sm transition-opacity duration-150",
          "[-webkit-mask-image:linear-gradient(to_left,black_55%,transparent)] [mask-image:linear-gradient(to_left,black_55%,transparent)]",
          "group-hover:opacity-100 group-focus-within:opacity-100",
          isSelected ? "bg-accent" : "bg-muted/85",
        )}
      />
    </li>
  );
});
