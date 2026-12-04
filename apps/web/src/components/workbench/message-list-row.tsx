import { memo, useMemo, type CSSProperties } from "react";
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
import { cn } from "@/lib/utils";
import type {
  CategorySummary,
  FolderFilterRole,
  MessageSummary,
} from "@/services/transport";
import { MarkTriagePopover } from "./mark-triage-popover";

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
          aria-label={`选择邮件：${message.subject}`}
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
                aria-label="未读"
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
                aria-label="含附件"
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
            {categoryMeta?.name ?? message.categoryId}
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
        data-testid="message-row-actions-overlay"
        className={cn(
          "pointer-events-none absolute inset-y-0 right-0 z-10 flex items-start justify-end pt-1.5 pr-2 pl-8 opacity-0 transition-opacity duration-150",
          "bg-gradient-to-l to-transparent",
          isSelected
            ? "from-accent/95 via-accent/75"
            : "from-background/90 via-background/65 group-hover:from-muted/90 group-hover:via-muted/65",
          "group-hover:opacity-100 group-focus-within:opacity-100 focus-within:opacity-100",
          "has-[[data-popup-open]]:opacity-100 has-[[aria-expanded='true']]:opacity-100",
        )}
      >
        <div
          data-testid="message-row-actions-pill"
          className={cn(
            "pointer-events-none flex items-center gap-0.5 rounded-md border border-border/70 px-1 py-0.5 shadow-sm backdrop-blur-md",
            isSelected ? "bg-accent/85" : "bg-background/80 dark:bg-card/85",
            "group-hover:pointer-events-auto group-focus-within:pointer-events-auto focus-within:pointer-events-auto",
            "has-[[data-popup-open]]:pointer-events-auto has-[[aria-expanded='true']]:pointer-events-auto",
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
                  ? `取消星标：${message.subject}`
                  : `加星标：${message.subject}`
              }
              title={message.isStarred ? "取消星标 (s)" : "加星标 (s)"}
              onClick={(event) => {
                event.stopPropagation();
                onToggleStar([message.id], !message.isStarred);
              }}
              className={cn(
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
                aria-label={`归档：${message.subject}`}
                title="归档 (e)"
                onClick={(event) => {
                  event.stopPropagation();
                  onArchiveMessages([message.id]);
                }}
                className="text-muted-foreground hover:text-foreground"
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
                    ? `取消归档：${message.subject}`
                    : `恢复到收件箱：${message.subject}`
                }
                title={effectiveFolder === "archive" ? "取消归档" : "恢复到收件箱"}
                onClick={(event) => {
                  event.stopPropagation();
                  onRestoreMessages([message.id], effectiveFolder);
                }}
                className="text-muted-foreground hover:text-foreground"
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
              aria-label={`不是垃圾邮件：${message.subject}`}
              title="不是垃圾邮件"
              onClick={(event) => {
                event.stopPropagation();
                onMarkNotSpam([message.id]);
              }}
              className="text-muted-foreground hover:text-foreground"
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
                aria-label={`举报垃圾邮件：${message.subject}`}
                title="举报垃圾邮件 (!)"
                onClick={(event) => {
                  event.stopPropagation();
                  onReportSpam([message.id]);
                }}
                className="text-muted-foreground hover:text-foreground"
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
              aria-label={`移至垃圾箱：${message.subject}`}
              title="移至垃圾箱 (#)"
              onClick={(event) => {
                event.stopPropagation();
                onTrashMessages([message.id]);
              }}
              className="text-muted-foreground hover:text-destructive"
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
              aria-label={`彻底删除：${message.subject}`}
              title="彻底删除"
              onClick={(event) => {
                event.stopPropagation();
                onExpungeMessage(message);
              }}
              className="text-destructive/80 hover:text-destructive"
            >
              <ShieldAlertIcon className="size-3.5" aria-hidden="true" />
            </Button>
          )}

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
                aria-label={`调整分类 / 提醒方式：${message.subject}`}
                title="调整分类 / 提醒方式"
                onClick={(event) => event.stopPropagation()}
                className="text-muted-foreground hover:text-foreground"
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
                ? `标为未读：${message.subject}`
                : `标为已读：${message.subject}`
            }
            title={message.isRead ? "标为未读" : "标为已读"}
            onClick={(event) => {
              event.stopPropagation();
              onToggleMessageRead(message.id, !message.isRead);
            }}
            className="text-muted-foreground hover:text-foreground"
          >
            {message.isRead ? (
              <MailIcon className="size-3.5" aria-hidden="true" />
            ) : (
              <MailOpenIcon className="size-3.5" aria-hidden="true" />
            )}
          </Button>
        </div>
      </div>
    </li>
  );
});
