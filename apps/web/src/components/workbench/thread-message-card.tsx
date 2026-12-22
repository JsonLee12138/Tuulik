import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChevronDownIcon, ChevronRightIcon } from "@animateicons/react/lucide";
import { ImageIcon, ImageOffIcon, PaperclipIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { requestExternalLinkAction } from "@/lib/external-link-preference";
import { formatDateTimeLabel, formatRelativeTime, formatSenderName } from "@/lib/format";
import { tokenizePlainTextLinks } from "@/lib/linkify-plain-text";
import { buildSandboxedMessageSrcDoc, buildSanitizedMessageUrl } from "@/lib/sandbox-preview-doc";
import type { ResolvedTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import type { MessageDetail, MessageTranslation, ThreadMessageItem } from "@/services/transport";

type ThreadAttachmentItem = ThreadMessageItem["attachments"][number];

function toMessageFolderRole(raw: string): MessageDetail["folderRole"] {
  switch (raw) {
    case "archive":
    case "spam":
    case "trash":
    case "sent":
    case "drafts":
      return raw;
    default:
      return "inbox";
  }
}

export interface ThreadMessageCardProps {
  item: ThreadMessageItem;
  resolvedSenderName?: string;
  viewMode: "html" | "plain";
  isExpanded: boolean;
  onToggleExpand: (messageId: string) => void;
  showQuote: boolean;
  onToggleQuote: (messageId: string) => void;
  translation: MessageTranslation | null;
  showTranslated: boolean;
  autoLoadRemoteImages: boolean;
  allowRemoteImages: boolean;
  onSetRemoteImages: (messageId: string, allow: boolean) => void;
  useDirectSanitizedSrc: boolean;
  resolvedTheme: ResolvedTheme;
  currentLocale: string;
  maskOtpInDisplay: boolean;
  renderCopyOtpButton: (messageId: string) => React.ReactNode;
  renderAttachmentButton: (messageId: string, attachment: ThreadAttachmentItem) => React.ReactNode;
}

export function ThreadMessageCard({
  item,
  resolvedSenderName,
  viewMode,
  isExpanded,
  onToggleExpand,
  showQuote,
  onToggleQuote,
  translation,
  showTranslated,
  autoLoadRemoteImages,
  allowRemoteImages,
  onSetRemoteImages,
  useDirectSanitizedSrc,
  resolvedTheme,
  currentLocale,
  maskOtpInDisplay,
  renderCopyOtpButton,
  renderAttachmentButton,
}: ThreadMessageCardProps) {
  const { t } = useTranslation("reading");
  const chevronIcon = useAnimatedIcon({ initial: false, hover: true });
  const [quoteHovered, setQuoteHovered] = useState(false);

  const senderDisplayName = resolvedSenderName ?? formatSenderName(item.fromName, item.fromEmail);
  const senderInitial = senderDisplayName.slice(0, 1).toUpperCase();
  const isOutbound = item.direction === "outbound";
  const hasTranslation = showTranslated && Boolean(translation);

  const previewSnippet = useMemo(() => {
    if (hasTranslation && translation) {
      const firstLine = translation.translatedBodyText
        .split(/\r?\n/)
        .map((line) => line.trim())
        .find((line) => line.length > 0);

      return firstLine ?? translation.translatedSubject ?? item.snippet;
    }

    return item.snippet;
  }, [hasTranslation, item.snippet, translation]);

  const resolvedHtmlUrl = useMemo(
    () =>
      buildSanitizedMessageUrl(item.sanitizedHtmlUrl, allowRemoteImages, resolvedTheme, {
        lang: hasTranslation && translation ? translation.targetLang : null,
        maskOtp: maskOtpInDisplay,
      }),
    [
      allowRemoteImages,
      hasTranslation,
      item.sanitizedHtmlUrl,
      maskOtpInDisplay,
      resolvedTheme,
      translation,
    ],
  );

  const fallbackSrcDoc = useMemo(() => {
    if (useDirectSanitizedSrc) {
      return "";
    }

    return buildSandboxedMessageSrcDoc(
      {
        id: item.id,
        accountId: item.accountId,
        threadId: item.threadId,
        fromName: item.fromName,
        fromEmail: item.fromEmail,
        toEmails: item.toEmails,
        ccEmails: item.ccEmails,
        subject: hasTranslation && translation ? translation.translatedSubject : item.subject,
        categoryId: item.categoryId,
        urgency: item.urgency,
        isRead: item.isRead,
        isStarred: item.isStarred,
        folderRole: toMessageFolderRole(item.folderRole),
        receivedAt: item.receivedAt,
        bodyText: hasTranslation && translation ? translation.translatedBodyText : item.bodyText,
        sanitizedHtmlUrl: item.sanitizedHtmlUrl,
        hasRemoteImages: item.hasRemoteImages,
        remoteImageCount: item.remoteImageCount,
        attachments: item.attachments,
        hasOtp: item.hasOtp,
        bodyTruncated: item.bodyTruncated,
      },
      resolvedTheme,
      allowRemoteImages,
      currentLocale,
    );
  }, [
    allowRemoteImages,
    currentLocale,
    hasTranslation,
    item,
    resolvedTheme,
    translation,
    useDirectSanitizedSrc,
  ]);

  const plainBodyText = useMemo(() => {
    if (hasTranslation && translation) {
      return translation.translatedBodyText;
    }

    return item.bodyTextMain || item.bodyText;
  }, [hasTranslation, item.bodyText, item.bodyTextMain, translation]);

  const plainTextSegments = useMemo(() => tokenizePlainTextLinks(plainBodyText), [plainBodyText]);

  if (!isExpanded) {
    return (
      <div data-testid={`thread-item-${item.id}`} data-expanded="false" className="bg-background">
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type="button"
                onClick={() => onToggleExpand(item.id)}
                className="flex w-full cursor-pointer items-center justify-between gap-3 px-5 py-3 text-left transition-colors hover:bg-muted/35"
                {...chevronIcon.triggerProps}
              />
            }
          >
            <div className="flex min-w-0 flex-1 items-center gap-3">
              <span
                aria-hidden="true"
                className="flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-xs font-semibold text-foreground"
              >
                {senderInitial}
              </span>
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <div className="flex min-w-0 items-center gap-1.5">
                  <span
                    className={cn(
                      "truncate text-sm text-foreground",
                      item.isRead ? "font-medium" : "font-semibold",
                    )}
                  >
                    {senderDisplayName}
                  </span>
                  {isOutbound && (
                    <Badge variant="secondary" className="h-4 shrink-0 px-1.5 text-[10px]">
                      {t("thread.outbound")}
                    </Badge>
                  )}
                </div>
                <span className="truncate text-xs text-muted-foreground">{previewSnippet}</span>
              </div>
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <time
                dateTime={item.receivedAt}
                title={formatDateTimeLabel(item.receivedAt)}
                className="text-xs tabular-nums text-muted-foreground"
              >
                {formatRelativeTime(item.receivedAt)} · {formatDateTimeLabel(item.receivedAt)}
              </time>
              <ChevronRightIcon
                size={14}
                className="size-3.5 text-muted-foreground"
                {...chevronIcon.iconProps}
              />
            </div>
          </TooltipTrigger>
          <TooltipContent side="top">{t("thread.expandMessage")}</TooltipContent>
        </Tooltip>
      </div>
    );
  }

  return (
    <article data-testid={`thread-item-${item.id}`} data-expanded="true" className="bg-background">
      <div className="flex flex-wrap items-start justify-between gap-2 px-5 py-3.5">
        <div className="flex min-w-0 flex-1 items-start gap-2.5 text-left">
          <span
            aria-hidden="true"
            className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-xs font-semibold text-foreground"
          >
            {senderInitial}
          </span>
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="truncate text-sm font-semibold text-foreground">
                {senderDisplayName}
              </span>
              <span className="truncate text-xs text-muted-foreground">
                &lt;{item.fromEmail}&gt;
              </span>
              {isOutbound && (
                <Badge variant="default" className="h-4 shrink-0 px-1.5 text-[10px]">
                  {t("thread.outbound")}
                </Badge>
              )}
            </div>
            {item.toEmails.length > 0 && (
              <p className="truncate text-xs text-muted-foreground">
                {t("header.to", { list: item.toEmails.join(", ") })}
              </p>
            )}
            {item.ccEmails.length > 0 && (
              <p className="truncate text-xs text-muted-foreground">
                {t("header.cc", { list: item.ccEmails.join(", ") })}
              </p>
            )}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          <time
            dateTime={item.receivedAt}
            title={formatDateTimeLabel(item.receivedAt)}
            className="text-xs tabular-nums text-muted-foreground"
          >
            {formatRelativeTime(item.receivedAt)} · {formatDateTimeLabel(item.receivedAt)}
          </time>
          {item.hasOtp === true && renderCopyOtpButton(item.id)}
          <ChevronDownIcon
            size={14}
            className="size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
        </div>
      </div>

      {item.attachments.length > 0 && (
        <div
          aria-label={t("header.attachmentsAria")}
          className="flex flex-wrap items-center gap-1.5 px-5 pb-2.5"
        >
          <span className="inline-flex items-center gap-1 text-[11px] font-medium text-muted-foreground">
            <PaperclipIcon className="size-3" aria-hidden="true" />
            {t("header.attachmentsCount", { count: item.attachments.length })}
          </span>
          {item.attachments.map((attachment) => renderAttachmentButton(item.id, attachment))}
        </div>
      )}

      {!autoLoadRemoteImages && item.hasRemoteImages && viewMode === "html" && (
        <div
          role="status"
          aria-live="polite"
          aria-label={t("remoteImages.regionLabel")}
          className={cn(
            "mx-5 mb-2 flex flex-wrap items-center justify-between gap-2 rounded-md border px-3 py-1.5 text-xs",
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
                ? t("remoteImages.allowed", { count: item.remoteImageCount })
                : t("remoteImages.blocked", { count: item.remoteImageCount })}
            </span>
          </div>
          {allowRemoteImages ? (
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => onSetRemoteImages(item.id, false)}
              className="h-6 bg-background/80 px-2 text-[11px]"
            >
              {t("remoteImages.reblock")}
            </Button>
          ) : (
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => onSetRemoteImages(item.id, true)}
              className="h-6 border-amber-600/30 bg-background/80 px-2 text-[11px] text-amber-950 hover:bg-background dark:border-amber-400/30 dark:text-amber-100"
            >
              {t("remoteImages.load")}
            </Button>
          )}
        </div>
      )}

      {viewMode === "plain" ? (
        <div className="max-w-3xl space-y-2 px-5 pb-4">
          <pre className="whitespace-pre-wrap break-words font-sans text-sm leading-7 text-foreground">
            {plainTextSegments.map((segment, index) =>
              segment.kind === "link" ? (
                <a
                  key={`${index}-${segment.href}`}
                  href={segment.href}
                  rel="noopener noreferrer"
                  title={segment.href}
                  onClick={(event) => {
                    event.preventDefault();
                    requestExternalLinkAction(segment.href);
                  }}
                  className="text-primary underline decoration-primary/50 underline-offset-2 hover:decoration-primary"
                >
                  {segment.text}
                </a>
              ) : (
                segment.text
              ),
            )}
          </pre>
          {!hasTranslation && item.bodyTextQuoted && (
            <div>
              <Tooltip open={quoteHovered ? true : undefined}>
                <TooltipTrigger
                  render={
                    <button
                      type="button"
                      onClick={() => onToggleQuote(item.id)}
                      onMouseEnter={() => setQuoteHovered(true)}
                      onMouseLeave={() => setQuoteHovered(false)}
                      className="inline-flex items-center rounded border border-border bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
                      aria-expanded={showQuote}
                      aria-label={t("thread.toggleQuote")}
                    />
                  }
                >
                  ···
                </TooltipTrigger>
                <TooltipContent side="right">{t("thread.toggleQuote")}</TooltipContent>
              </Tooltip>
              {showQuote && (
                <pre className="mt-2 whitespace-pre-wrap break-words border-l-2 border-border pl-3 font-sans text-xs leading-6 text-muted-foreground">
                  {item.bodyTextQuoted}
                </pre>
              )}
            </div>
          )}
        </div>
      ) : (
        <div className="border-t border-border/40 bg-background">
          {useDirectSanitizedSrc && resolvedHtmlUrl ? (
            <iframe
              key={`${item.id}-${hasTranslation && translation ? translation.targetLang : "orig"}`}
              sandbox="allow-popups allow-popups-to-escape-sandbox"
              referrerPolicy="no-referrer"
              src={resolvedHtmlUrl}
              title={t("iframeTitle", { subject: item.subject })}
              className="h-[52svh] min-h-[300px] w-full border-0 bg-background"
            />
          ) : (
            <iframe
              key={`${item.id}-${hasTranslation && translation ? translation.targetLang : "orig"}`}
              sandbox=""
              referrerPolicy="no-referrer"
              srcDoc={fallbackSrcDoc}
              data-resolved-html-url={resolvedHtmlUrl ?? undefined}
              title={t("iframeTitle", { subject: item.subject })}
              className="h-[52svh] min-h-[300px] w-full border-0 bg-background"
            />
          )}
        </div>
      )}
    </article>
  );
}
