import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import {
  ArchiveIcon,
  ArrowLeftIcon,
  BellOffIcon,
  CodeXmlIcon,
  CopyIcon,
  DownloadIcon,
  FileTextIcon,
  LanguagesIcon,
  MailIcon,
  MailOpenIcon,
  ShieldCheckIcon,
  StarIcon,
  TagIcon,
  Trash2Icon,
  TriangleAlertIcon,
  UndoIcon,
} from "@animateicons/react/lucide";
import { ImageIcon, ImageOffIcon, Loader2Icon, PaperclipIcon, RefreshCwIcon } from "lucide-react";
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { QuickReplyComposer, type QuickReplyLaunchIntent } from "./quick-reply-composer";
import { isMessageNotFoundError } from "@/lib/error";
import { requestExternalLinkAction } from "@/lib/external-link-preference";
import { tokenizePlainTextLinks } from "@/lib/linkify-plain-text";
import { useAutoLoadRemoteImages } from "@/lib/remote-images-preference";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import {
  formatBytes,
  formatDateTimeLabel,
  formatRelativeTime,
  formatSenderName,
  getUrgencyMeta,
  resolveEffectiveMessageFolder,
} from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { buildSandboxedMessageSrcDoc, buildSanitizedMessageUrl } from "@/lib/sandbox-preview-doc";
import { useTheme } from "@/lib/theme";
import {
  setScopeShowTranslated,
  startScopeTranslation,
  useScopeTranslation,
} from "@/lib/translation-manager";
import { cn, isString } from "@/lib/utils";
import { useRecordMessageBehavior } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import { useDownloadMessageAttachment, useMessageDetail } from "@/services/queries/messages";
import type {
  CategorySummary,
  FolderFilterRole,
  MessageTranslation,
  TuulikTransport,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import type { CleanupPlanRequest } from "./confirm-cleanup-dialog";
import { MarkTriagePopover } from "./mark-triage-popover";
import { ThreadMessageCard } from "./thread-message-card";
import {
  getNativeLanguageLabel,
  resolveInitialThreadExpandedSet,
  resolveThreadSenderDisplayName,
  toggleThreadExpandedSet,
  TRANSLATION_LANGUAGE_OPTIONS,
} from "./thread-view-helpers";
import { UnsubscribeResultBanner } from "./unsubscribe-result-banner";
import { useTargetUnsubscribe } from "./use-target-unsubscribe";

// Session-level deduplication per transport instance so re-renders or mobile pane toggles never double-report `opened`.
const MAX_REPORTED_OPENED_CACHE = 5_000;
const reportedOpenedByTransport = new WeakMap<TuulikTransport, Set<string>>();

export interface ReadingPaneProps {
  messageId: string | null;
  categoriesById: Map<string, CategorySummary>;
  activeFolder?: FolderFilterRole;
  hasMessages?: boolean;
  onMessageMissing?: (messageId: string) => void;
  onToggleRead: (messageId: string, nextIsRead: boolean) => void;
  onToggleStar?: (messageId: string, nextStarred: boolean) => void;
  onArchiveMessage?: (messageId: string) => void;
  onTrashMessage?: (messageId: string) => void;
  onReportSpam?: (messageId: string) => void;
  onRestoreMessage?: (messageId: string, fromFolder: FolderFilterRole) => void;
  onMarkNotSpam?: (messageId: string) => void;
  onRequestCleanup?: (request: CleanupPlanRequest) => void;
  quickReplyIntent?: QuickReplyLaunchIntent | null;
  onConsumeQuickReplyIntent?: (nonce: string) => void;
  showBackButton?: boolean;
  onBackToList?: () => void;
}

type ReadingViewMode = "html" | "plain";

export function ReadingPane({
  messageId,
  categoriesById,
  activeFolder = "inbox",
  hasMessages = true,
  onMessageMissing,
  onToggleRead,
  onToggleStar,
  onArchiveMessage,
  onTrashMessage,
  onReportSpam,
  onRestoreMessage,
  onMarkNotSpam,
  onRequestCleanup,
  quickReplyIntent = null,
  onConsumeQuickReplyIntent,
  showBackButton = false,
  onBackToList,
}: ReadingPaneProps) {
  const { t, i18n } = useTranslation("reading");
  const currentLocale = i18n.resolvedLanguage ?? i18n.language;
  const transport = useTuulikTransport();
  const { resolvedTheme } = useTheme();
  const detailQuery = useMessageDetail(messageId);
  const { mutateAsync: recordBehavior } = useRecordMessageBehavior();

  const {
    result: unsubResult,
    error: unsubError,
    isPending: isUnsubscribing,
    trigger: handleUnsubscribeSender,
    dismiss: dismissUnsubscribe,
  } = useTargetUnsubscribe(messageId);

  const [viewMode, setViewMode] = useState<ReadingViewMode>("html");
  const [targetLang, setTargetLang] = useState<string>("zh-CN");

  const [expandedThreadState, setExpandedThreadState] = useState<{
    scopeKey: string | null;
    ids: Set<string>;
  }>({ scopeKey: null, ids: new Set() });

  const [expandedQuoteState, setExpandedQuoteState] = useState<{
    scopeKey: string | null;
    ids: Set<string>;
  }>({ scopeKey: null, ids: new Set() });

  const { mutateAsync: downloadAttachment } = useDownloadMessageAttachment();
  const [downloadingAttachmentId, setDownloadingAttachmentId] = useState<string | null>(null);
  // Per-message consent map: allowing remote images on one message never leaks to other messages.
  const [allowedRemoteImageIds, setAllowedRemoteImageIds] = useState<Set<string>>(() => new Set());

  const detail = detailQuery.data ?? null;
  const reportedMissingIdRef = useRef<string | null>(null);

  const isMissingMessageError = Boolean(
    messageId && detailQuery.error && isMessageNotFoundError(detailQuery.error),
  );

  useEffect(() => {
    if (!messageId || detailQuery.isSuccess) {
      reportedMissingIdRef.current = null;

      return;
    }

    if (
      detailQuery.isError &&
      !detailQuery.isFetching &&
      isMessageNotFoundError(detailQuery.error) &&
      reportedMissingIdRef.current !== messageId
    ) {
      reportedMissingIdRef.current = messageId;
      onMessageMissing?.(messageId);
    }
  }, [
    detailQuery.error,
    detailQuery.isError,
    detailQuery.isFetching,
    detailQuery.isSuccess,
    messageId,
    onMessageMissing,
  ]);

  const privacyQuery = useQuery({
    queryKey: ["privacy-settings"],
    queryFn: async () =>
      transport.getPrivacySettings ? transport.getPrivacySettings() : { maskOtpInDisplay: false },
    staleTime: 30_000,
  });

  const maskOtpInDisplay = privacyQuery.data?.maskOtpInDisplay ?? false;

  const threadQuery = useQuery({
    queryKey: ["thread-messages", messageId],
    enabled: Boolean(messageId),
    queryFn: async () => {
      if (!messageId || !transport.getThreadMessages) {
        return null;
      }

      return transport.getThreadMessages({ messageId });
    },
    staleTime: 15_000,
  });

  const threadMessages = useMemo(
    () => (threadQuery.data && threadQuery.data.messageCount > 1 ? threadQuery.data.messages : []),
    [threadQuery.data],
  );

  const isThreadView = threadMessages.length > 1;
  const scopeKey = isThreadView && threadQuery.data ? threadQuery.data.threadId : messageId;

  const scopeTranslation = useScopeTranslation(scopeKey);

  const activeTranslations: Record<string, MessageTranslation> = useMemo(
    () => scopeTranslation?.byMessageId ?? {},
    [scopeTranslation],
  );

  const primaryTranslation =
    (detail ? activeTranslations[detail.id] : undefined) ??
    Object.values(activeTranslations)[0] ??
    null;

  const translateProgress = scopeTranslation?.progress ?? null;
  const isTranslating = translateProgress !== null;
  const showTranslated = Boolean(scopeTranslation?.showTranslated && primaryTranslation);

  const expandedThreadIds = useMemo(() => {
    if (!isThreadView) {
      return new Set<string>();
    }

    if (expandedThreadState.scopeKey === scopeKey && expandedThreadState.ids.size > 0) {
      return expandedThreadState.ids;
    }

    return resolveInitialThreadExpandedSet(threadMessages);
  }, [
    expandedThreadState.ids,
    expandedThreadState.scopeKey,
    isThreadView,
    scopeKey,
    threadMessages,
  ]);

  const expandedQuoteIds =
    expandedQuoteState.scopeKey === scopeKey ? expandedQuoteState.ids : new Set<string>();

  const setShowTranslated = (next: boolean) => {
    if (!scopeKey) {
      return;
    }

    setScopeShowTranslated(scopeKey, next);
  };

  const handleTranslate = (lang = targetLang, force = false) => {
    if (!detail?.id || !scopeKey || !transport.translateMessage || isTranslating) {
      return;
    }

    const targetIds = isThreadView ? threadMessages.map((m) => m.id) : [detail.id];
    setTargetLang(lang);

    startScopeTranslation({
      transport,
      scopeKey,
      messageIds: targetIds,
      targetLang: lang,
      force,
      fallbackErrorMessage: t("translation.failedFallback"),
      onError: (firstErrorMessage) => {
        toast.add({
          type: "error",
          title: t("translation.failedTitle"),
          description: firstErrorMessage,
        });
      },
    });
  };

  const handleDownloadAttachmentForMessage = async (
    targetMessageId: string,
    attachmentId: string,
    attachmentFilename: string,
  ) => {
    if (!targetMessageId || downloadingAttachmentId) {
      return;
    }

    setDownloadingAttachmentId(attachmentId);

    try {
      const res = await downloadAttachment({
        messageId: targetMessageId,
        attachmentId,
      });

      if (res.savedPath) {
        toast.add({
          type: "success",
          title: t("header.downloadSuccessTitle"),
          description: t("header.downloadSavedToPath", { path: res.savedPath }),
        });

        return;
      }

      if (res.dataBase64) {
        const binary = window.atob(res.dataBase64);
        const bytes = new Uint8Array(binary.length);

        for (let i = 0; i < binary.length; i += 1) {
          bytes[i] = binary.charCodeAt(i);
        }

        const blob = new Blob([bytes], {
          type: res.mimeType || "application/octet-stream",
        });

        const url = URL.createObjectURL(blob);
        const link = document.createElement("a");
        link.href = url;
        link.download = res.filename || attachmentFilename;
        document.body.appendChild(link);
        link.click();
        link.remove();
        setTimeout(() => URL.revokeObjectURL(url), 1000);
        toast.add({
          type: "success",
          title: t("header.downloadSuccessTitle"),
          description: t("header.downloadBrowserSuccess", {
            filename: res.filename || attachmentFilename,
          }),
        });
      }
    } catch (error) {
      toast.add({
        type: "error",
        title: t("header.downloadFailedTitle"),
        description: sanitizeCredentialError(error, undefined, t("header.downloadFailedFallback")),
      });
    } finally {
      setDownloadingAttachmentId(null);
    }
  };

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

    if (reportedSet.size >= MAX_REPORTED_OPENED_CACHE) {
      const oldestKey = reportedSet.values().next().value;

      if (oldestKey !== undefined) {
        reportedSet.delete(oldestKey);
      }
    }

    reportedSet.add(detail.id);
    void recordBehavior({ messageId: detail.id, action: "opened" }).catch(() => {
      // Silent best-effort telemetry: never interrupt reading on transient failure.
    });
  }, [detail?.id, recordBehavior, transport]);
  const [autoLoadRemoteImages] = useAutoLoadRemoteImages();

  const allowRemoteImages =
    autoLoadRemoteImages || (detail ? allowedRemoteImageIds.has(detail.id) : false);

  const categoryList = useMemo(() => Array.from(categoriesById.values()), [categoriesById]);

  const resolvedHtmlUrl = useMemo(() => {
    if (!detail) {
      return null;
    }

    return buildSanitizedMessageUrl(detail.sanitizedHtmlUrl, allowRemoteImages, resolvedTheme, {
      lang: showTranslated && primaryTranslation ? primaryTranslation.targetLang : null,
      maskOtp: maskOtpInDisplay,
    });
  }, [
    detail,
    allowRemoteImages,
    resolvedTheme,
    showTranslated,
    primaryTranslation,
    maskOtpInDisplay,
  ]);

  const useDirectSanitizedSrc = transport.mode === "tauri" && Boolean(resolvedHtmlUrl);

  const fallbackSrcDoc = useMemo(() => {
    if (!detail || useDirectSanitizedSrc) {
      return "";
    }

    const effectiveDetail =
      showTranslated && primaryTranslation
        ? {
            ...detail,
            subject: primaryTranslation.translatedSubject,
            bodyText: primaryTranslation.translatedBodyText,
          }
        : detail;

    return buildSandboxedMessageSrcDoc(
      effectiveDetail,
      resolvedTheme,
      allowRemoteImages,
      currentLocale,
    );
  }, [
    detail,
    useDirectSanitizedSrc,
    resolvedTheme,
    allowRemoteImages,
    currentLocale,
    showTranslated,
    primaryTranslation,
  ]);

  const plainTextSegments = useMemo(
    () => (detail ? tokenizePlainTextLinks(detail.bodyText) : []),
    [detail],
  );

  const backIcon = useAnimatedIcon({ initial: true, hover: true });
  const htmlViewIcon = useAnimatedIcon({ initial: true, hover: true });
  const plainViewIcon = useAnimatedIcon({ initial: true, hover: true });
  const readToggleIcon = useAnimatedIcon({ initial: true, hover: true });
  const triageIcon = useAnimatedIcon({ initial: true, hover: true });
  const unsubscribeIcon = useAnimatedIcon({ initial: true, hover: true });
  const starIcon = useAnimatedIcon({ initial: true, hover: true });
  const restoreIcon = useAnimatedIcon({ initial: true, hover: true });
  const notSpamIcon = useAnimatedIcon({ initial: true, hover: true });
  const archiveIcon = useAnimatedIcon({ initial: true, hover: true });
  const reportSpamIcon = useAnimatedIcon({ initial: true, hover: true });
  const trashIcon = useAnimatedIcon({ initial: true, hover: true });
  const translateIcon = useAnimatedIcon({ initial: true, hover: true });

  const setRemoteImagesForMessage = (targetId: string, allow: boolean) => {
    setAllowedRemoteImageIds((prev) => {
      const next = new Set(prev);

      if (allow) {
        next.add(targetId);
      } else {
        next.delete(targetId);
      }

      return next;
    });
  };

  const setRemoteImagesForCurrentMessage = (allow: boolean) => {
    if (!detail) {
      return;
    }

    setRemoteImagesForMessage(detail.id, allow);
  };

  const renderEmptyState = () => (
    <section
      data-tour="reading-pane-empty"
      aria-label={t("regionLabel")}
      className="flex h-full min-h-0 flex-col bg-background p-6"
    >
      {showBackButton && onBackToList && (
        <div className="mb-3">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={onBackToList}
            {...backIcon.triggerProps}
            className="h-7 gap-1 px-2 text-xs"
          >
            <ArrowLeftIcon size={14} className="size-3.5" {...backIcon.iconProps} />
            {t("backToList")}
          </Button>
        </div>
      )}
      <div className="flex flex-1 flex-col items-center justify-center">
        <Empty className="border-0">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <MailOpenIcon className="size-5" aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle className="text-sm">
              {hasMessages ? t("emptyTitle") : t("noMessagesTitle")}
            </EmptyTitle>
            <EmptyDescription className="text-xs">
              {hasMessages ? t("emptyDescription") : t("noMessagesDescription")}
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </div>
    </section>
  );

  if (!messageId) {
    return renderEmptyState();
  }

  if (detailQuery.isLoading || (detailQuery.isPending && !detailQuery.error)) {
    return (
      <section
        aria-label={t("loadingLabel")}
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

  if (isMissingMessageError) {
    return renderEmptyState();
  }

  if (detailQuery.error || !detail) {
    const errorMessage = sanitizeCredentialError(
      detailQuery.error,
      undefined,
      t("loadErrorFallback"),
    );

    return (
      <section
        aria-label={t("regionLabel")}
        className="flex h-full min-h-0 flex-col bg-background p-5"
      >
        {showBackButton && onBackToList && (
          <div className="mb-3">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={onBackToList}
              {...backIcon.triggerProps}
              className="h-7 gap-1 px-2 text-xs"
            >
              <ArrowLeftIcon size={14} className="size-3.5" {...backIcon.iconProps} />
              {t("backToList")}
            </Button>
          </div>
        )}
        <Alert variant="destructive">
          <AlertTitle>{t("loadErrorTitle")}</AlertTitle>
          <AlertDescription className="mt-1 space-y-2">
            <p>{errorMessage}</p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => void detailQuery.refetch()}
            >
              <RefreshCwIcon className="size-3.5" aria-hidden="true" />
              {t("reload")}
            </Button>
          </AlertDescription>
        </Alert>
      </section>
    );
  }

  const urgency = getUrgencyMeta(detail.urgency);

  const urgencyLabel = (() => {
    switch (detail.urgency) {
      case "instant":
        return t("urgencyZh.instant");
      case "digest":
        return t("urgencyZh.digest");
      case "silent":
        return t("urgencyZh.silent");
      default:
        return t("urgencyZh.fallback");
    }
  })();

  const categoryMeta = categoriesById.get(detail.categoryId);
  const senderDisplayName = formatSenderName(detail.fromName, detail.fromEmail);
  const senderInitial = senderDisplayName.slice(0, 1).toUpperCase();

  const notifyUpcomingAction = (label: string, description: string) => {
    toast.add({
      type: "info",
      title: label,
      description,
    });
  };

  return (
    <section aria-label={t("regionLabel")} className="flex h-full min-h-0 flex-col bg-background">
      {/* Top Action Bar */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-2">
        <div className="flex min-w-0 items-center gap-2">
          {showBackButton && onBackToList && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={onBackToList}
              {...backIcon.triggerProps}
              className="h-7 gap-1 px-2 text-xs"
            >
              <ArrowLeftIcon size={14} className="size-3.5" {...backIcon.iconProps} />
              {t("backToList")}
            </Button>
          )}
          <Badge
            variant="outline"
            className={cn("h-5 rounded-sm px-1.5 text-[11px]", urgency.badgeClass)}
          >
            {urgency.shortLabel} · {urgencyLabel}
          </Badge>
          <span className="truncate text-xs text-muted-foreground">
            {getLocalizedCategoryName(detail.categoryId, categoryMeta?.name)}
          </span>
        </div>

        <div className="flex min-w-0 max-w-full flex-wrap items-center justify-end gap-1">
          {/* HTML Sandbox vs Plain Text View Switcher */}
          <div
            role="group"
            aria-label={t("viewMode.groupLabel")}
            className="mr-1 inline-flex shrink-0 items-center rounded-md border border-border bg-muted/40 p-0.5"
          >
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant={viewMode === "html" ? "secondary" : "ghost"}
                    size="icon-sm"
                    aria-pressed={viewMode === "html"}
                    aria-label={t("viewMode.html")}
                    onClick={() => setViewMode("html")}
                    {...htmlViewIcon.triggerProps}
                  />
                }
              >
                <CodeXmlIcon size={14} className="size-3.5" {...htmlViewIcon.iconProps} />
              </TooltipTrigger>
              <TooltipContent side="bottom">{t("viewMode.htmlTooltip")}</TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant={viewMode === "plain" ? "secondary" : "ghost"}
                    size="icon-sm"
                    aria-pressed={viewMode === "plain"}
                    aria-label={t("viewMode.plain")}
                    onClick={() => setViewMode("plain")}
                    {...plainViewIcon.triggerProps}
                  />
                }
              >
                <FileTextIcon size={14} className="size-3.5" {...plainViewIcon.iconProps} />
              </TooltipTrigger>
              <TooltipContent side="bottom">{t("viewMode.plainTooltip")}</TooltipContent>
            </Tooltip>
          </div>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label={detail.isRead ? t("actions.markUnread") : t("actions.markRead")}
                  onClick={() => onToggleRead(detail.id, !detail.isRead)}
                  {...readToggleIcon.triggerProps}
                />
              }
            >
              {detail.isRead ? (
                <MailIcon size={14} className="size-3.5" {...readToggleIcon.iconProps} />
              ) : (
                <MailOpenIcon size={14} className="size-3.5" {...readToggleIcon.iconProps} />
              )}
            </TooltipTrigger>
            <TooltipContent side="bottom">
              {detail.isRead ? t("actions.markUnreadTooltip") : t("actions.markReadTooltip")}
            </TooltipContent>
          </Tooltip>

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
            tooltip={t("actions.markTriageTooltip")}
            tooltipSide="bottom"
            trigger={
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label={t("actions.markTriage")}
                {...triageIcon.triggerProps}
              >
                <TagIcon size={14} className="size-3.5" {...triageIcon.iconProps} />
              </Button>
            }
          />

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  disabled={isUnsubscribing}
                  aria-busy={isUnsubscribing}
                  onClick={() => void handleUnsubscribeSender()}
                  aria-label={t("actions.unsubscribe")}
                  {...unsubscribeIcon.triggerProps}
                />
              }
            >
              {isUnsubscribing ? (
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <BellOffIcon size={14} className="size-3.5" {...unsubscribeIcon.iconProps} />
              )}
            </TooltipTrigger>
            <TooltipContent side="bottom">
              {isUnsubscribing
                ? t("actions.unsubscribingTooltip")
                : t("actions.unsubscribeTooltip")}
            </TooltipContent>
          </Tooltip>

          {onToggleStar && (
            <Tooltip>
              <TooltipTrigger
                render={
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-pressed={detail.isStarred}
                    aria-label={detail.isStarred ? t("actions.unstar") : t("actions.star")}
                    onClick={() => onToggleStar(detail.id, !detail.isStarred)}
                    {...starIcon.triggerProps}
                  />
                }
              >
                <StarIcon
                  size={14}
                  className={cn(
                    "size-3.5",
                    detail.isStarred
                      ? "[&_path]:fill-amber-400 text-amber-500"
                      : "text-muted-foreground",
                  )}
                  {...starIcon.iconProps}
                />
              </TooltipTrigger>
              <TooltipContent side="bottom">
                {detail.isStarred ? t("actions.unstarTooltip") : t("actions.starTooltip")}
              </TooltipContent>
            </Tooltip>
          )}

          {(() => {
            const effectiveFolder = resolveEffectiveMessageFolder(detail.folderRole, activeFolder);

            return (
              <>
                {(effectiveFolder === "archive" || effectiveFolder === "trash") &&
                  onRestoreMessage && (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={
                              effectiveFolder === "archive"
                                ? t("actions.unarchive")
                                : t("actions.restoreToInbox")
                            }
                            onClick={() => onRestoreMessage(detail.id, effectiveFolder)}
                            {...restoreIcon.triggerProps}
                          />
                        }
                      >
                        <UndoIcon size={14} className="size-3.5" {...restoreIcon.iconProps} />
                      </TooltipTrigger>
                      <TooltipContent side="bottom">
                        {effectiveFolder === "archive"
                          ? t("actions.unarchiveTooltip")
                          : t("actions.restoreToInboxTooltip")}
                      </TooltipContent>
                    </Tooltip>
                  )}

                {effectiveFolder === "spam" && onMarkNotSpam && (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t("actions.notSpam")}
                          onClick={() => onMarkNotSpam(detail.id)}
                          {...notSpamIcon.triggerProps}
                        />
                      }
                    >
                      <ShieldCheckIcon size={14} className="size-3.5" {...notSpamIcon.iconProps} />
                    </TooltipTrigger>
                    <TooltipContent side="bottom">{t("actions.notSpamTooltip")}</TooltipContent>
                  </Tooltip>
                )}

                {effectiveFolder !== "archive" &&
                  effectiveFolder !== "trash" &&
                  effectiveFolder !== "spam" && (
                    <Tooltip>
                      <TooltipTrigger
                        render={
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label={t("actions.archiveAria")}
                            onClick={() => {
                              if (onArchiveMessage) {
                                onArchiveMessage(detail.id);
                              } else if (onRequestCleanup) {
                                onRequestCleanup({
                                  scope: "selectedMessages",
                                  accountId: detail.accountId,
                                  categoryId: detail.categoryId,
                                  messageIds: [detail.id],
                                  action: "archive",
                                  scopeLabel: t("actions.archiveScopeLabel", {
                                    sender: senderDisplayName,
                                  }),
                                });
                              } else {
                                notifyUpcomingAction(
                                  t("actions.archivePreviewTitle"),
                                  t("actions.archivePreviewDescription"),
                                );
                              }
                            }}
                            {...archiveIcon.triggerProps}
                          />
                        }
                      >
                        <ArchiveIcon size={14} className="size-3.5" {...archiveIcon.iconProps} />
                      </TooltipTrigger>
                      <TooltipContent side="bottom">{t("actions.archiveTooltip")}</TooltipContent>
                    </Tooltip>
                  )}

                {effectiveFolder !== "spam" && effectiveFolder !== "trash" && onReportSpam && (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t("actions.reportSpam")}
                          onClick={() => onReportSpam(detail.id)}
                          {...reportSpamIcon.triggerProps}
                        />
                      }
                    >
                      <TriangleAlertIcon
                        size={14}
                        className="size-3.5"
                        {...reportSpamIcon.iconProps}
                      />
                    </TooltipTrigger>
                    <TooltipContent side="bottom">{t("actions.reportSpamTooltip")}</TooltipContent>
                  </Tooltip>
                )}

                {effectiveFolder !== "trash" ? (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t("actions.trash")}
                          onClick={() => {
                            if (onTrashMessage) {
                              onTrashMessage(detail.id);
                            } else if (onRequestCleanup) {
                              onRequestCleanup({
                                scope: "selectedMessages",
                                accountId: detail.accountId,
                                categoryId: detail.categoryId,
                                messageIds: [detail.id],
                                action: "trash",
                                scopeLabel: t("actions.trashScopeLabel", {
                                  sender: senderDisplayName,
                                }),
                              });
                            } else {
                              notifyUpcomingAction(
                                t("actions.trashPreviewTitle"),
                                t("actions.trashPreviewDescription"),
                              );
                            }
                          }}
                          {...trashIcon.triggerProps}
                        />
                      }
                    >
                      <Trash2Icon size={14} className="size-3.5" {...trashIcon.iconProps} />
                    </TooltipTrigger>
                    <TooltipContent side="bottom">{t("actions.trashTooltip")}</TooltipContent>
                  </Tooltip>
                ) : (
                  <Tooltip>
                    <TooltipTrigger
                      render={
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon-sm"
                          aria-label={t("actions.expunge")}
                          onClick={() => {
                            if (onRequestCleanup) {
                              onRequestCleanup({
                                scope: "selectedMessages",
                                accountId: detail.accountId,
                                categoryId: detail.categoryId,
                                messageIds: [detail.id],
                                action: "expunge",
                                scopeLabel: t("actions.expungeScopeLabel", {
                                  sender: senderDisplayName,
                                }),
                              });
                            } else {
                              notifyUpcomingAction(
                                t("actions.expungePreviewTitle"),
                                t("actions.expungePreviewDescription"),
                              );
                            }
                          }}
                          {...trashIcon.triggerProps}
                          className="text-destructive hover:bg-destructive/10 hover:text-destructive"
                        />
                      }
                    >
                      <Trash2Icon size={14} className="size-3.5" {...trashIcon.iconProps} />
                    </TooltipTrigger>
                    <TooltipContent side="bottom">{t("actions.expungeTooltip")}</TooltipContent>
                  </Tooltip>
                )}
              </>
            );
          })()}

          {detail.hasOtp === true && <CopyOtpButton key={detail.id} messageId={detail.id} />}

          {transport.translateMessage && (
            <div data-tour="reading-translate" className="flex items-center gap-1">
              <Select
                value={targetLang}
                onValueChange={(next) => {
                  if (isString(next) && next.length > 0) {
                    setTargetLang(next);
                  }
                }}
              >
                <SelectTrigger
                  size="sm"
                  aria-label={t("translation.targetLangAria")}
                  data-testid="reading-translate-lang-select"
                  className="h-7 min-w-24 px-2 text-[11px]"
                >
                  <SelectValue>{getNativeLanguageLabel(targetLang)}</SelectValue>
                </SelectTrigger>
                <SelectContent align="end" alignItemWithTrigger={false}>
                  {TRANSLATION_LANGUAGE_OPTIONS.map((opt) => (
                    <SelectItem key={opt.code} value={opt.code} className="text-xs">
                      {opt.nativeLabel}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Button
                      type="button"
                      variant={showTranslated ? "secondary" : "outline"}
                      size="sm"
                      className="h-7 gap-1 px-2 text-[11px]"
                      disabled={isTranslating}
                      onClick={() => handleTranslate(targetLang, showTranslated)}
                      data-testid="reading-translate-btn"
                      {...translateIcon.triggerProps}
                    />
                  }
                >
                  {isTranslating ? (
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <LanguagesIcon size={12} className="size-3" {...translateIcon.iconProps} />
                  )}
                  <span>
                    {isTranslating && translateProgress && translateProgress.total > 1
                      ? t("translation.translatingProgress", translateProgress)
                      : isTranslating
                        ? t("translation.translating")
                        : showTranslated
                          ? t("translation.retranslate")
                          : t("translation.translate")}
                  </span>
                </TooltipTrigger>
                <TooltipContent side="bottom">
                  {showTranslated
                    ? t("translation.retranslateTooltip")
                    : t("translation.translateTooltip")}
                </TooltipContent>
              </Tooltip>
            </div>
          )}
        </div>
      </div>

      {/* Original / Translated Toggle Bar */}
      {primaryTranslation && (
        <div
          data-testid="reading-translation-bar"
          className="flex shrink-0 items-center justify-between gap-2 border-b border-border bg-muted/35 px-4 py-1.5 text-xs"
        >
          <span className="text-muted-foreground">
            {showTranslated
              ? t("translation.translatedTo", {
                  language: getNativeLanguageLabel(primaryTranslation.targetLang),
                })
              : t("translation.showingOriginal")}
          </span>
          <div className="flex items-center gap-1">
            <Button
              type="button"
              size="xs"
              variant={!showTranslated ? "secondary" : "ghost"}
              onClick={() => setShowTranslated(false)}
            >
              {t("translation.original")}
            </Button>
            <Button
              type="button"
              size="xs"
              variant={showTranslated ? "secondary" : "ghost"}
              onClick={() => setShowTranslated(true)}
            >
              {t("translation.translated")}
            </Button>
          </div>
        </div>
      )}

      {/* Unified Gmail-style Conversation View OR Single-Message View */}
      {isThreadView ? (
        <ScrollArea className="min-h-0 flex-1 bg-background">
          <div className="flex flex-col">
            <header className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-5 py-3.5">
              <div className="flex min-w-0 flex-1 items-center gap-2">
                <h2 className="break-words text-base font-semibold leading-snug tracking-tight text-foreground">
                  {showTranslated && primaryTranslation
                    ? primaryTranslation.translatedSubject
                    : detail.subject}
                </h2>
                <Badge variant="secondary" className="h-5 shrink-0 px-1.5 text-[11px]">
                  {t("thread.messageCount", { count: threadMessages.length })}
                </Badge>
              </div>
            </header>

            {(unsubResult || unsubError) && (
              <div className="border-b border-border px-5 py-2">
                <UnsubscribeResultBanner
                  result={unsubResult}
                  error={unsubError}
                  isRetrying={isUnsubscribing}
                  onRetry={() => void handleUnsubscribeSender()}
                  onDismiss={dismissUnsubscribe}
                />
              </div>
            )}

            <div data-testid="reading-thread-stack" className="divide-y divide-border">
              {threadMessages.map((item) => {
                const isExpanded = expandedThreadIds.has(item.id);
                const resolvedSenderName = resolveThreadSenderDisplayName(item, threadMessages);

                const itemAllowRemoteImages =
                  autoLoadRemoteImages || allowedRemoteImageIds.has(item.id);

                return (
                  <ThreadMessageCard
                    key={item.id}
                    item={item}
                    resolvedSenderName={resolvedSenderName}
                    viewMode={viewMode}
                    isExpanded={isExpanded}
                    onToggleExpand={(id) =>
                      setExpandedThreadState((prev) => {
                        const current =
                          prev.scopeKey === scopeKey && prev.ids.size > 0
                            ? prev.ids
                            : resolveInitialThreadExpandedSet(threadMessages);

                        return {
                          scopeKey,
                          ids: toggleThreadExpandedSet(current, id),
                        };
                      })
                    }
                    showQuote={expandedQuoteIds.has(item.id)}
                    onToggleQuote={(id) =>
                      setExpandedQuoteState((prev) => {
                        const base = prev.scopeKey === scopeKey ? prev.ids : new Set<string>();
                        const next = new Set(base);

                        if (next.has(id)) {
                          next.delete(id);
                        } else {
                          next.add(id);
                        }

                        return { scopeKey, ids: next };
                      })
                    }
                    translation={activeTranslations[item.id] ?? null}
                    showTranslated={showTranslated}
                    autoLoadRemoteImages={autoLoadRemoteImages}
                    allowRemoteImages={itemAllowRemoteImages}
                    onSetRemoteImages={setRemoteImagesForMessage}
                    useDirectSanitizedSrc={useDirectSanitizedSrc}
                    resolvedTheme={resolvedTheme}
                    currentLocale={currentLocale}
                    maskOtpInDisplay={maskOtpInDisplay}
                    renderCopyOtpButton={(id) => <CopyOtpButton key={id} messageId={id} />}
                    renderAttachmentButton={(msgId, attachment) => (
                      <AttachmentDownloadButton
                        key={attachment.id}
                        attachment={attachment}
                        isDownloading={downloadingAttachmentId === attachment.id}
                        disabled={downloadingAttachmentId !== null}
                        downloadingLabel={t("header.downloadingAttachment", {
                          filename: attachment.filename,
                        })}
                        onDownload={() =>
                          void handleDownloadAttachmentForMessage(
                            msgId,
                            attachment.id,
                            attachment.filename,
                          )
                        }
                      />
                    )}
                  />
                );
              })}
            </div>
          </div>
        </ScrollArea>
      ) : (
        <>
          {/* Message Metadata Header */}
          <header className="max-h-[28svh] shrink-0 space-y-2.5 overflow-y-auto border-b border-border px-5 py-3.5">
            <h2 className="break-words text-base font-semibold leading-snug tracking-tight text-foreground">
              {showTranslated && primaryTranslation
                ? primaryTranslation.translatedSubject
                : detail.subject}
            </h2>

            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="flex min-w-0 flex-1 items-start gap-2.5">
                <span
                  aria-hidden="true"
                  className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-xs font-semibold text-foreground"
                >
                  {senderInitial}
                </span>
                <div className="min-w-0 space-y-0.5">
                  <div className="flex flex-wrap items-baseline gap-1.5">
                    <span className="truncate text-sm font-medium text-foreground">
                      {senderDisplayName}
                    </span>
                    <span className="truncate text-xs text-muted-foreground">
                      &lt;{detail.fromEmail}&gt;
                    </span>
                  </div>
                  {detail.toEmails.length > 0 && (
                    <p className="truncate text-xs text-muted-foreground">
                      {t("header.to", { list: detail.toEmails.join(", ") })}
                    </p>
                  )}
                  {detail.ccEmails.length > 0 && (
                    <p className="truncate text-xs text-muted-foreground">
                      {t("header.cc", { list: detail.ccEmails.join(", ") })}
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
                aria-label={t("header.attachmentsAria")}
                className="flex flex-wrap items-center gap-1.5 pt-1"
              >
                <span className="inline-flex items-center gap-1 text-[11px] font-medium text-muted-foreground">
                  <PaperclipIcon className="size-3" aria-hidden="true" />
                  {t("header.attachmentsCount", { count: detail.attachments.length })}
                </span>
                {detail.attachments.map((attachment) => (
                  <AttachmentDownloadButton
                    key={attachment.id}
                    attachment={attachment}
                    isDownloading={downloadingAttachmentId === attachment.id}
                    disabled={downloadingAttachmentId !== null}
                    downloadingLabel={t("header.downloadingAttachment", {
                      filename: attachment.filename,
                    })}
                    onDownload={() =>
                      void handleDownloadAttachmentForMessage(
                        detail.id,
                        attachment.id,
                        attachment.filename,
                      )
                    }
                  />
                ))}
              </div>
            )}

            {(unsubResult || unsubError) && (
              <div className="pt-1">
                <UnsubscribeResultBanner
                  result={unsubResult}
                  error={unsubError}
                  isRetrying={isUnsubscribing}
                  onRetry={() => void handleUnsubscribeSender()}
                  onDismiss={dismissUnsubscribe}
                />
              </div>
            )}
          </header>

          {/* Remote Images Anti-Tracking Banner (only shown when auto-load is disabled) */}
          {!autoLoadRemoteImages && detail.hasRemoteImages && viewMode === "html" && (
            <div
              role="status"
              aria-live="polite"
              aria-label={t("remoteImages.regionLabel")}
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
                    ? t("remoteImages.allowed", { count: detail.remoteImageCount })
                    : t("remoteImages.blocked", { count: detail.remoteImageCount })}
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
                    {t("remoteImages.reblock")}
                  </Button>
                ) : (
                  <Button
                    type="button"
                    variant="outline"
                    size="xs"
                    onClick={() => setRemoteImagesForCurrentMessage(true)}
                    className="h-6 border-amber-600/30 bg-background/80 px-2 text-[11px] text-amber-950 hover:bg-background dark:border-amber-400/30 dark:text-amber-100"
                  >
                    {t("remoteImages.load")}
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
                  {showTranslated && primaryTranslation
                    ? primaryTranslation.translatedBodyText
                    : plainTextSegments.map((segment, index) =>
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
              </div>
            </ScrollArea>
          ) : (
            <div className="relative flex min-h-0 flex-1 flex-col bg-background">
              {useDirectSanitizedSrc && resolvedHtmlUrl ? (
                <iframe
                  key={detail.id}
                  sandbox="allow-popups allow-popups-to-escape-sandbox"
                  referrerPolicy="no-referrer"
                  src={resolvedHtmlUrl}
                  title={t("iframeTitle", { subject: detail.subject })}
                  className="h-full w-full flex-1 border-0 bg-background"
                />
              ) : (
                <iframe
                  key={detail.id}
                  sandbox=""
                  referrerPolicy="no-referrer"
                  srcDoc={fallbackSrcDoc}
                  data-resolved-html-url={resolvedHtmlUrl ?? undefined}
                  title={t("iframeTitle", { subject: detail.subject })}
                  className="h-full w-full flex-1 border-0 bg-background"
                />
              )}
            </div>
          )}
        </>
      )}
      <QuickReplyComposer
        key={detail.id}
        message={detail}
        quickReplyIntent={quickReplyIntent}
        onConsumeQuickReplyIntent={onConsumeQuickReplyIntent}
      />
    </section>
  );
}

function AttachmentDownloadButton({
  attachment,
  isDownloading,
  disabled,
  downloadingLabel,
  onDownload,
}: {
  attachment: {
    id: string;
    filename: string;
    mimeType: string;
    sizeBytes: number;
  };
  isDownloading: boolean;
  disabled: boolean;
  downloadingLabel: string;
  onDownload: () => void;
}) {
  const downloadIcon = useAnimatedIcon({ initial: false, hover: true });

  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onDownload}
      {...downloadIcon.triggerProps}
      aria-label={isDownloading ? downloadingLabel : attachment.filename}
      className="inline-flex max-w-full cursor-pointer items-center gap-1.5 rounded-md border border-border bg-muted/40 px-2 py-1 text-[11px] text-foreground transition-colors hover:border-primary/40 hover:bg-accent disabled:cursor-wait disabled:opacity-70"
    >
      {isDownloading ? (
        <Loader2Icon className="size-3 shrink-0 animate-spin text-primary" aria-hidden="true" />
      ) : (
        <DownloadIcon
          size={12}
          className="size-3 shrink-0 text-muted-foreground"
          {...downloadIcon.iconProps}
        />
      )}
      <span className="truncate font-medium">{attachment.filename}</span>
      <span className="shrink-0 text-[10px] text-muted-foreground">
        {attachment.mimeType} · {formatBytes(attachment.sizeBytes)}
      </span>
    </button>
  );
}

const OTP_FALLBACK_TOAST_ID = "tuulik-otp-copied-fallback-toast";
const OTP_FALLBACK_TOAST_TIMEOUT_MS = 3_000;

function CopyOtpButton({ messageId }: { messageId: string }) {
  const { t } = useTranslation("otp");
  const transport = useTuulikTransport();
  const [copyingMessageId, setCopyingMessageId] = useState<string | null>(null);
  const copyOtpIcon = useAnimatedIcon({ initial: true, hover: true });
  const latestMessageIdRef = useRef(messageId);
  const isCopying = copyingMessageId === messageId;

  useEffect(() => {
    latestMessageIdRef.current = messageId;
  }, [messageId]);

  const handleCopy = async () => {
    if (isCopying) {
      return;
    }

    const targetMessageId = messageId;
    setCopyingMessageId(targetMessageId);

    try {
      const result = await transport.copyMessageOtp({ messageId: targetMessageId });

      if (latestMessageIdRef.current !== targetMessageId) {
        return;
      }

      if (!result.copied) {
        toast.add({
          id: OTP_FALLBACK_TOAST_ID,
          type: "info",
          title: t("copyToast.unavailableTitle"),
          description: t("copyToast.unavailableDescription"),
          timeout: OTP_FALLBACK_TOAST_TIMEOUT_MS,
        });

        return;
      }

      if (result.fallbackToastRequired || !result.nativeNoticeSent) {
        toast.add({
          id: OTP_FALLBACK_TOAST_ID,
          type: "success",
          title: t("copyToast.successTitle"),
          description: t("copyToast.successDescription"),
          timeout: OTP_FALLBACK_TOAST_TIMEOUT_MS,
        });
      }
    } catch (error) {
      if (latestMessageIdRef.current !== targetMessageId) {
        return;
      }

      toast.add({
        id: OTP_FALLBACK_TOAST_ID,
        type: "error",
        title: t("copyToast.errorTitle"),
        description: sanitizeCredentialError(error, undefined, t("copyToast.errorDescription")),
        timeout: OTP_FALLBACK_TOAST_TIMEOUT_MS,
      });
    } finally {
      setCopyingMessageId((current) => (current === targetMessageId ? null : current));
    }
  };

  return (
    <Button
      type="button"
      variant="outline"
      size="xs"
      disabled={isCopying}
      onClick={() => void handleCopy()}
      aria-label={t("copyAction.label")}
      {...copyOtpIcon.triggerProps}
      className="h-7 shrink-0 gap-1 px-2 text-[11px] whitespace-nowrap"
    >
      {isCopying ? (
        <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
      ) : (
        <CopyIcon size={12} className="size-3" {...copyOtpIcon.iconProps} />
      )}
      <span>{isCopying ? t("copyAction.copying") : t("copyAction.label")}</span>
    </Button>
  );
}
