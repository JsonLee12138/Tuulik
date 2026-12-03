import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArchiveIcon,
  ArrowLeftIcon,
  BellOffIcon,
  Code2Icon,
  FileTextIcon,
  ImageIcon,
  ImageOffIcon,
  Loader2Icon,
  LockIcon,
  MailIcon,
  MailOpenIcon,
  PaperclipIcon,
  RefreshCwIcon,
  ShieldCheckIcon,
  TagIcon,
  Trash2Icon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import {
  formatBytes,
  formatDateTimeLabel,
  formatRelativeTime,
  getUrgencyMeta,
} from "@/lib/format";
import {
  buildSandboxedMessageSrcDoc,
  buildSanitizedMessageUrl,
} from "@/lib/sandbox-preview-doc";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { useUnsubscribeSender } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useMessageDetail } from "@/services/queries/messages";
import type {
  CategorySummary,
  TuulikTransport,
  UnsubscribeSenderResult,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import type { CleanupPlanRequest } from "./cleanup-review-dialog";
import { MarkTriagePopover } from "./mark-triage-popover";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";

// Session-level deduplication per transport instance so re-renders or mobile pane toggles never double-report `opened`.
const reportedOpenedByTransport = new WeakMap<TuulikTransport, Set<string>>();

export interface ReadingPaneProps {
  messageId: string | null;
  categoriesById: Map<string, CategorySummary>;
  onToggleRead: (messageId: string, nextIsRead: boolean) => void;
  onRequestCleanup?: (request: CleanupPlanRequest) => void;
  showBackButton?: boolean;
  onBackToList?: () => void;
}

type ReadingViewMode = "html" | "plain";

export function ReadingPane({
  messageId,
  categoriesById,
  onToggleRead,
  onRequestCleanup,
  showBackButton = false,
  onBackToList,
}: ReadingPaneProps) {
  const transport = useTuulikTransport();
  const { resolvedTheme } = useTheme();
  const detailQuery = useMessageDetail(messageId);
  const unsubscribeMutation = useUnsubscribeSender();
  const [viewMode, setViewMode] = useState<ReadingViewMode>("html");
  // Per-message consent map: allowing remote images on one message never leaks to other messages.
  const [allowedRemoteImageIds, setAllowedRemoteImageIds] = useState<Set<string>>(
    () => new Set(),
  );
  const [trackedMessageId, setTrackedMessageId] = useState<string | null>(messageId);
  const [unsubResult, setUnsubResult] = useState<UnsubscribeSenderResult | null>(
    null,
  );
  const [unsubError, setUnsubError] = useState<string | null>(null);
  const activeMessageIdRef = useRef<string | null>(messageId);
  const unsubSeqRef = useRef(0);

  if (trackedMessageId !== messageId) {
    setTrackedMessageId(messageId);
    setUnsubResult(null);
    setUnsubError(null);
  }

  useEffect(() => {
    activeMessageIdRef.current = messageId;
    unsubSeqRef.current += 1;
  }, [messageId]);

  const detail = detailQuery.data ?? null;

  // Silent behavior telemetry on opening a message, deduplicated per session & transport.
  useEffect(() => {
    if (!detail?.id) {
      return;
    }
    let reportedSet = reportedOpenedByTransport.get(transport);
    if (!reportedSet) {
      reportedSet = new Set<string>();
      reportedOpenedByTransport.set(transport, reportedSet);
    }
    if (reportedSet.has(detail.id)) {
      return;
    }
    reportedSet.add(detail.id);
    void transport
      .recordMessageBehavior({ messageId: detail.id, action: "opened" })
      .catch(() => {
        // Silent best-effort telemetry: never interrupt reading on transient failure.
      });
  }, [detail?.id, transport]);
  const allowRemoteImages = detail ? allowedRemoteImageIds.has(detail.id) : false;
  const categoryList = useMemo(
    () => Array.from(categoriesById.values()),
    [categoriesById],
  );

  const resolvedHtmlUrl = useMemo(() => {
    if (!detail) {
      return null;
    }
    return buildSanitizedMessageUrl(detail.sanitizedHtmlUrl, allowRemoteImages);
  }, [detail, allowRemoteImages]);

  const useDirectSanitizedSrc =
    transport.mode === "tauri" && Boolean(resolvedHtmlUrl);

  const fallbackSrcDoc = useMemo(() => {
    if (!detail || useDirectSanitizedSrc) {
      return "";
    }
    return buildSandboxedMessageSrcDoc(detail, resolvedTheme, allowRemoteImages);
  }, [detail, useDirectSanitizedSrc, resolvedTheme, allowRemoteImages]);

  const setRemoteImagesForCurrentMessage = (allow: boolean) => {
    if (!detail) {
      return;
    }
    setAllowedRemoteImageIds((prev) => {
      const next = new Set(prev);
      if (allow) {
        next.add(detail.id);
      } else {
        next.delete(detail.id);
      }
      return next;
    });
  };

  if (!messageId) {
    return (
      <section
        aria-label="邮件阅读区"
        className="flex h-full min-h-0 flex-col items-center justify-center bg-background p-6"
      >
        <Empty className="border-0">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <MailOpenIcon className="size-5" aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle className="text-sm">选择一封邮件开始安全阅读</EmptyTitle>
            <EmptyDescription className="text-xs">
              所有 HTML 正文均在严格最小权限的零脚本沙盒容器中隔离渲染。
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </section>
    );
  }

  if (detailQuery.isLoading) {
    return (
      <section
        aria-label="邮件阅读区加载中"
        role="status"
        className="flex h-full min-h-0 flex-col bg-background p-5"
      >
        <div className="space-y-4">
          <div className="flex items-center justify-between gap-2">
            <Skeleton className="h-5 w-40" />
            <Skeleton className="h-6 w-28" />
          </div>
          <Skeleton className="h-6 w-3/4" />
          <div className="flex items-center gap-3">
            <Skeleton className="size-8 rounded-full" />
            <div className="space-y-1.5">
              <Skeleton className="h-3.5 w-48" />
              <Skeleton className="h-3 w-64" />
            </div>
          </div>
          <Separator />
          <div className="space-y-2.5 pt-2">
            <Skeleton className="h-4 w-full" />
            <Skeleton className="h-4 w-11/12" />
            <Skeleton className="h-4 w-5/6" />
            <Skeleton className="h-4 w-2/3" />
          </div>
        </div>
      </section>
    );
  }

  if (detailQuery.error || !detail) {
    const errorMessage = sanitizeCredentialError(
      detailQuery.error,
      undefined,
      "无法加载邮件详情，请检查本地守护进程连接后重试。",
    );
    return (
      <section
        aria-label="安全沙盒邮件阅读区"
        className="flex h-full min-h-0 flex-col bg-background p-5"
      >
        {showBackButton && onBackToList && (
          <div className="mb-3">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={onBackToList}
              className="h-7 gap-1 px-2 text-xs"
            >
              <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
              返回列表
            </Button>
          </div>
        )}
        <Alert variant="destructive">
          <AlertTitle>邮件详情加载失败</AlertTitle>
          <AlertDescription className="mt-1 space-y-2">
            <p>{errorMessage}</p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void detailQuery.refetch()}
            >
              <RefreshCwIcon className="size-3.5" aria-hidden="true" />
              重新加载
            </Button>
          </AlertDescription>
        </Alert>
      </section>
    );
  }

  const urgency = getUrgencyMeta(detail.urgency);
  const categoryMeta = categoriesById.get(detail.categoryId);
  const senderInitial = (detail.fromName || detail.fromEmail).slice(0, 1).toUpperCase();

  const notifyUpcomingAction = (label: string, description: string) => {
    toast.add({
      type: "info",
      title: label,
      description,
    });
  };

  const handleUnsubscribeSender = async () => {
    if (unsubscribeMutation.isPending) {
      return;
    }
    const targetId = detail.id;
    const seq = unsubSeqRef.current + 1;
    unsubSeqRef.current = seq;
    setUnsubResult(null);
    setUnsubError(null);
    try {
      const result = await unsubscribeMutation.mutateAsync({ messageId: targetId });
      if (
        activeMessageIdRef.current !== targetId ||
        unsubSeqRef.current !== seq
      ) {
        return;
      }
      setUnsubResult(result);
    } catch (error) {
      if (
        activeMessageIdRef.current !== targetId ||
        unsubSeqRef.current !== seq
      ) {
        return;
      }
      setUnsubError(
        sanitizeCredentialError(error, undefined, "一键退订请求失败，请稍后重试"),
      );
    }
  };

  return (
    <section
      aria-label="安全沙盒邮件阅读区"
      className="flex h-full min-h-0 flex-col bg-background"
    >
      {/* Top Action Bar */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-2">
        <div className="flex min-w-0 items-center gap-2">
          {showBackButton && onBackToList && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={onBackToList}
              className="h-7 gap-1 px-2 text-xs"
            >
              <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
              返回列表
            </Button>
          )}
          <Badge
            variant="outline"
            className={cn("h-5 rounded-sm px-1.5 text-[11px]", urgency.badgeClass)}
          >
            {urgency.shortLabel} · {urgency.zhLabel}
          </Badge>
          <span className="truncate text-xs text-muted-foreground">
            {categoryMeta?.name ?? detail.categoryId}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          {/* HTML Sandbox vs Plain Text View Switcher */}
          <div
            role="group"
            aria-label="正文阅读模式"
            className="mr-1 inline-flex items-center rounded-md border border-border bg-muted/40 p-0.5"
          >
            <Button
              type="button"
              variant={viewMode === "html" ? "secondary" : "ghost"}
              size="xs"
              aria-pressed={viewMode === "html"}
              onClick={() => setViewMode("html")}
              className="h-6 gap-1 px-2 text-[11px]"
            >
              <Code2Icon className="size-3" aria-hidden="true" />
              HTML 沙盒
            </Button>
            <Button
              type="button"
              variant={viewMode === "plain" ? "secondary" : "ghost"}
              size="xs"
              aria-pressed={viewMode === "plain"}
              onClick={() => setViewMode("plain")}
              className="h-6 gap-1 px-2 text-[11px]"
            >
              <FileTextIcon className="size-3" aria-hidden="true" />
              纯文本
            </Button>
          </div>

          <Button
            type="button"
            variant="outline"
            size="xs"
            onClick={() => onToggleRead(detail.id, !detail.isRead)}
            className="h-7 gap-1 px-2 text-[11px]"
          >
            {detail.isRead ? (
              <>
                <MailIcon className="size-3" aria-hidden="true" />
                标为未读
              </>
            ) : (
              <>
                <MailOpenIcon className="size-3" aria-hidden="true" />
                标为已读
              </>
            )}
          </Button>

          <MarkTriagePopover
            message={{
              id: detail.id,
              subject: detail.subject,
              fromName: detail.fromName,
              fromEmail: detail.fromEmail,
              categoryId: detail.categoryId,
              urgency: detail.urgency,
            }}
            categories={categoryList}
            align="end"
            trigger={
              <Button
                type="button"
                variant="outline"
                size="xs"
                aria-label="调整分类 / 提醒方式"
                title="调整分类 / 提醒方式"
                className="h-7 gap-1 px-2 text-[11px]"
              >
                <TagIcon className="size-3" aria-hidden="true" />
                <span className="hidden sm:inline">调整分类 / 提醒方式</span>
              </Button>
            }
          />

          <Button
            type="button"
            variant="outline"
            size="xs"
            disabled={unsubscribeMutation.isPending}
            onClick={() => void handleUnsubscribeSender()}
            aria-label="退订发件人"
            className="h-7 gap-1 px-2 text-[11px]"
          >
            {unsubscribeMutation.isPending ? (
              <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
            ) : (
              <BellOffIcon className="size-3" aria-hidden="true" />
            )}
            <span className="hidden sm:inline">退订发件人</span>
          </Button>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="归档此邮件"
                  onClick={() => {
                    if (onRequestCleanup) {
                      onRequestCleanup({
                        scope: "selectedMessages",
                        accountId: detail.accountId,
                        categoryId: detail.categoryId,
                        messageIds: [detail.id],
                        action: "archive",
                        scopeLabel: `单封归档：${detail.fromName}`,
                      });
                    } else {
                      notifyUpcomingAction(
                        "归档预览",
                        "请在工作台上下文中发起 Mark-and-Review 归档确认。",
                      );
                    }
                  }}
                />
              }
            >
              <ArchiveIcon className="size-3.5" aria-hidden="true" />
            </TooltipTrigger>
            <TooltipContent>归档</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="移至垃圾箱"
                  onClick={() => {
                    if (onRequestCleanup) {
                      onRequestCleanup({
                        scope: "selectedMessages",
                        accountId: detail.accountId,
                        categoryId: detail.categoryId,
                        messageIds: [detail.id],
                        action: "trash",
                        scopeLabel: `移至垃圾箱：${detail.fromName}`,
                      });
                    } else {
                      notifyUpcomingAction(
                        "可逆移至垃圾箱",
                        "请在工作台上下文中发起 Mark-and-Review 清理确认。",
                      );
                    }
                  }}
                />
              }
            >
              <Trash2Icon className="size-3.5" aria-hidden="true" />
            </TooltipTrigger>
            <TooltipContent>移至垃圾箱</TooltipContent>
          </Tooltip>
        </div>
      </div>

      {/* Message Metadata Header */}
      <header className="shrink-0 space-y-2.5 border-b border-border px-5 py-3.5">
        <h2 className="text-base font-semibold leading-snug tracking-tight text-foreground">
          {detail.subject}
        </h2>

        <div className="flex flex-wrap items-start justify-between gap-2">
          <div className="flex min-w-0 items-start gap-2.5">
            <span
              aria-hidden="true"
              className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-xs font-semibold text-foreground"
            >
              {senderInitial}
            </span>
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-baseline gap-1.5">
                <span className="truncate text-sm font-medium text-foreground">
                  {detail.fromName}
                </span>
                <span className="truncate text-xs text-muted-foreground">
                  &lt;{detail.fromEmail}&gt;
                </span>
              </div>
              {detail.toEmails.length > 0 && (
                <p className="truncate text-xs text-muted-foreground">
                  收件人：{detail.toEmails.join(", ")}
                </p>
              )}
              {detail.ccEmails.length > 0 && (
                <p className="truncate text-xs text-muted-foreground">
                  抄送：{detail.ccEmails.join(", ")}
                </p>
              )}
            </div>
          </div>

          <time
            dateTime={detail.receivedAt}
            title={formatDateTimeLabel(detail.receivedAt)}
            className="shrink-0 text-xs tabular-nums text-muted-foreground"
          >
            {formatRelativeTime(detail.receivedAt)} · {formatDateTimeLabel(detail.receivedAt)}
          </time>
        </div>

        {/* Attachments list */}
        {detail.attachments.length > 0 && (
          <div
            aria-label="邮件附件列表"
            className="flex flex-wrap items-center gap-1.5 pt-1"
          >
            <span className="inline-flex items-center gap-1 text-[11px] font-medium text-muted-foreground">
              <PaperclipIcon className="size-3" aria-hidden="true" />
              附件 ({detail.attachments.length})
            </span>
            {detail.attachments.map((attachment) => (
              <span
                key={attachment.id}
                className="inline-flex max-w-full items-center gap-1.5 rounded-md border border-border bg-muted/40 px-2 py-1 text-[11px] text-foreground"
              >
                <span className="truncate font-medium">{attachment.filename}</span>
                <span className="shrink-0 text-[10px] text-muted-foreground">
                  {attachment.mimeType} · {formatBytes(attachment.sizeBytes)}
                </span>
              </span>
            ))}
          </div>
        )}

        {(unsubResult || unsubError) && (
          <div className="pt-1">
            <UnsubscribeResultBanner
              result={unsubResult}
              error={unsubError}
              isRetrying={unsubscribeMutation.isPending}
              onRetry={() => void handleUnsubscribeSender()}
              onDismiss={() => {
                setUnsubResult(null);
                setUnsubError(null);
              }}
            />
          </div>
        )}
      </header>

      {/* Remote Images Anti-Tracking Banner */}
      {detail.hasRemoteImages && viewMode === "html" && (
        <div
          role="status"
          aria-live="polite"
          aria-label="远程图片防追踪提示"
          className={cn(
            "flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-4 py-2 text-xs",
            allowRemoteImages
              ? "border-emerald-500/25 bg-emerald-500/8 text-emerald-900 dark:border-emerald-400/20 dark:bg-emerald-400/10 dark:text-emerald-200"
              : "border-amber-500/25 bg-amber-500/8 text-amber-900 dark:border-amber-400/20 dark:bg-amber-400/10 dark:text-amber-200",
          )}
        >
          <div className="flex min-w-0 items-center gap-2">
            {allowRemoteImages ? (
              <ImageIcon className="size-3.5 shrink-0" aria-hidden="true" />
            ) : (
              <ImageOffIcon className="size-3.5 shrink-0" aria-hidden="true" />
            )}
            <span className="truncate">
              {allowRemoteImages
                ? `已仅对当前邮件临时允许加载 ${detail.remoteImageCount} 张远程图片（仍禁止脚本执行）`
                : `已阻断 ${detail.remoteImageCount} 张远程图片（防追踪）`}
            </span>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            {allowRemoteImages ? (
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => setRemoteImagesForCurrentMessage(false)}
                className="h-6 bg-background/80 px-2 text-[11px]"
              >
                重新阻断远程图片
              </Button>
            ) : (
              <Button
                type="button"
                variant="outline"
                size="xs"
                onClick={() => setRemoteImagesForCurrentMessage(true)}
                className="h-6 border-amber-600/30 bg-background/80 px-2 text-[11px] text-amber-950 hover:bg-background dark:border-amber-400/30 dark:text-amber-100"
              >
                加载远程图片
              </Button>
            )}
          </div>
        </div>
      )}

      {/* Body Container: Strict Sandboxed Iframe or Plain Text */}
      {viewMode === "plain" ? (
        <ScrollArea className="min-h-0 flex-1 bg-background">
          <div className="max-w-3xl px-6 py-5">
            <pre className="whitespace-pre-wrap break-words font-sans text-sm leading-7 text-foreground">
              {detail.bodyText}
            </pre>
          </div>
        </ScrollArea>
      ) : (
        <div className="relative flex min-h-0 flex-1 flex-col bg-background">
          {useDirectSanitizedSrc && resolvedHtmlUrl ? (
            <iframe
              key={detail.id}
              sandbox=""
              referrerPolicy="no-referrer"
              src={resolvedHtmlUrl}
              title={`安全沙盒邮件正文：${detail.subject}`}
              className="h-full w-full flex-1 border-0 bg-background"
            />
          ) : (
            <iframe
              key={detail.id}
              sandbox=""
              referrerPolicy="no-referrer"
              srcDoc={fallbackSrcDoc}
              data-resolved-html-url={resolvedHtmlUrl ?? undefined}
              title={`安全沙盒邮件正文：${detail.subject}`}
              className="h-full w-full flex-1 border-0 bg-background"
            />
          )}
        </div>
      )}

      {/* Security Sandbox Footer */}
      <Separator />
      <footer className="flex shrink-0 items-center justify-between gap-2 bg-muted/30 px-4 py-1.5 text-[11px] text-muted-foreground">
        <span className="flex items-center gap-1.5 truncate">
          <LockIcon
            className="size-3 shrink-0 text-emerald-600 dark:text-emerald-400"
            aria-hidden="true"
          />
          <span className="truncate">
            最小权限沙盒隔离：<code className="font-mono text-[10px]">sandbox=&quot;&quot;</code>{" "}
            · <code className="font-mono text-[10px]">no-referrer</code> · 零脚本渲染
          </span>
        </span>
        <span className="hidden shrink-0 items-center gap-1 sm:inline-flex">
          <ShieldCheckIcon className="size-3" aria-hidden="true" />
          {useDirectSanitizedSrc ? "tuulik-mail:// 清洗流" : "Browser Mock 沙盒流"}
        </span>
      </footer>
    </section>
  );
}
