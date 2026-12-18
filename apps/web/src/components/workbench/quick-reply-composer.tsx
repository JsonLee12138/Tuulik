import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ReplyIcon, SendIcon } from "@animateicons/react/lucide";
import {
  AlertCircleIcon,
  AlertTriangleIcon,
  ChevronDownIcon,
  Loader2Icon,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { cn } from "@/lib/utils";
import {
  MAX_QUICK_REPLY_CHARS,
  countQuickReplyChars,
  formatQuickReplyError,
  getQuickReplyToastContent,
} from "@/lib/quick-reply-copy";
import { useSendQuickReply } from "@/services/queries/messages";
import { useTuulikTransport } from "@/services/transport/context";
import type { MessageDetail } from "@/services/transport";

export interface QuickReplyLaunchIntent {
  nonce: string;
  messageId: string;
  mode: "openQuickReply" | "retryFailedReply";
  failedReplyId: string | null;
}

export interface QuickReplyComposerProps {
  message: MessageDetail;
  quickReplyIntent?: QuickReplyLaunchIntent | null;
  onConsumeQuickReplyIntent?: (nonce: string) => void;
}

interface ComposerNotice {
  tone: "error" | "warning";
  text: string;
}

function generateIdempotencyKey(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return `qr-${crypto.randomUUID()}`;
  }
  return `qr-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

export function QuickReplyComposer({
  message,
  quickReplyIntent = null,
  onConsumeQuickReplyIntent,
}: QuickReplyComposerProps) {
  const { t } = useTranslation("composer");
  const replyIcon = useAnimatedIcon({ initial: true, hover: true });
  const sendIcon = useAnimatedIcon({ initial: true, hover: true });
  const transport = useTuulikTransport();
  const sendMutation = useSendQuickReply();

  const matchesIntent = quickReplyIntent?.messageId === message.id;
  const recipientEmail = message.fromEmail.trim();
  const recipientLabel = message.fromName
    ? `${message.fromName} <${recipientEmail}>`
    : recipientEmail;
  const isBlockedFolder =
    message.folderRole === "sent" || message.folderRole === "drafts";
  const hasRetryDraftIntent =
    matchesIntent && quickReplyIntent?.mode === "retryFailedReply";
  const canCompose = (!isBlockedFolder && Boolean(recipientEmail)) || hasRetryDraftIntent;

  const [expanded, setExpanded] = useState<boolean>(Boolean(matchesIntent));
  const [bodyText, setBodyText] = useState("");
  const [notice, setNotice] = useState<ComposerNotice | null>(null);
  const [resolvedDraftNonce, setResolvedDraftNonce] = useState<string | null>(null);
  const [confirmationNeeded, setConfirmationNeeded] = useState(false);

  const idempotencyKeyRef = useRef<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  const activeIntentNonce =
    matchesIntent && quickReplyIntent ? quickReplyIntent.nonce : null;

  const needsRetryDraft = Boolean(
    matchesIntent &&
      quickReplyIntent?.mode === "retryFailedReply" &&
      quickReplyIntent.failedReplyId,
  );
  const loadingDraft =
    needsRetryDraft && resolvedDraftNonce !== activeIntentNonce;

  useEffect(() => {
    if (!matchesIntent || !quickReplyIntent) {
      return;
    }

    const targetNonce = quickReplyIntent.nonce;
    if (
      quickReplyIntent.mode === "retryFailedReply" &&
      quickReplyIntent.failedReplyId
    ) {
      let cancelled = false;
      void transport
        .getOutboundReply({ replyId: quickReplyIntent.failedReplyId })
        .then((draft) => {
          if (cancelled) {
            return;
          }
          setExpanded(true);
          setResolvedDraftNonce(targetNonce);
          if (draft) {
            setBodyText(draft.bodyText);
            idempotencyKeyRef.current = null;
            if (draft.status === "uncertain") {
              setConfirmationNeeded(true);
              setNotice({
                tone: "warning",
                text: t("errors.uncertainNotice"),
              });
            } else {
              setConfirmationNeeded(false);
              setNotice({
                tone: "error",
                text: formatQuickReplyError(
                  draft.errorMessage,
                  t("errors.retryDraftFallback"),
                ),
              });
            }
          }
          onConsumeQuickReplyIntent?.(targetNonce);
          window.requestAnimationFrame(() => {
            const el = textareaRef.current;
            if (el) {
              el.focus();
              const len = el.value.length;
              el.setSelectionRange(len, len);
            }
          });
        })
        .catch((error: unknown) => {
          if (cancelled) {
            return;
          }
          setExpanded(true);
          setResolvedDraftNonce(targetNonce);
          setNotice({
            tone: "error",
            text: formatQuickReplyError(error, t("errors.loadDraftFallback")),
          });
          onConsumeQuickReplyIntent?.(targetNonce);
        });

      return () => {
        cancelled = true;
      };
    }

    const frameId = window.requestAnimationFrame(() => {
      setExpanded(true);
      textareaRef.current?.focus();
      onConsumeQuickReplyIntent?.(targetNonce);
    });
    return () => {
      window.cancelAnimationFrame(frameId);
    };
  }, [matchesIntent, onConsumeQuickReplyIntent, quickReplyIntent, t, transport]);

  if (!canCompose) {
    return null;
  }

  const charCount = countQuickReplyChars(bodyText);
  const isTooLong = charCount > MAX_QUICK_REPLY_CHARS;
  const isEmpty = bodyText.trim().length === 0;
  const isSending = sendMutation.isPending;

  function handleBodyChange(nextValue: string) {
    setBodyText(nextValue);
    idempotencyKeyRef.current = null;
    if (notice) {
      setNotice(null);
    }
  }

  async function handleSend() {
    if (isSending) {
      return;
    }
    if (isEmpty) {
      setNotice({ tone: "error", text: t("errors.empty") });
      textareaRef.current?.focus();
      return;
    }
    if (isTooLong) {
      setNotice({
        tone: "error",
        text: t("errors.tooLong"),
      });
      return;
    }

    setNotice(null);
    idempotencyKeyRef.current ??= generateIdempotencyKey();

    try {
      const result = await sendMutation.mutateAsync({
        parentMessageId: message.id,
        bodyText,
        idempotencyKey: idempotencyKeyRef.current,
      });

      if (result.status === "sent") {
        idempotencyKeyRef.current = null;
        setBodyText("");
        setConfirmationNeeded(false);
        setNotice(null);
        setExpanded(false);
        if (activeIntentNonce) {
          onConsumeQuickReplyIntent?.(activeIntentNonce);
        }
        toast.add({
          id: `quick-reply-${result.replyId}`,
          ...getQuickReplyToastContent(result),
        });
        return;
      }

      idempotencyKeyRef.current = null;
      if (result.status === "uncertain") {
        setConfirmationNeeded(true);
        setNotice({
          tone: "warning",
          text: t("errors.uncertainNotice"),
        });
      } else {
        setConfirmationNeeded(false);
        setNotice({
          tone: "error",
          text: formatQuickReplyError(
            result.errorMessage,
            t("errors.sendFailedFallback"),
          ),
        });
      }
      toast.add({
        id: `quick-reply-${result.replyId}`,
        ...getQuickReplyToastContent(result),
      });
    } catch (error) {
      idempotencyKeyRef.current = null;
      setNotice({
        tone: "error",
        text: formatQuickReplyError(error, t("errors.sendRetryLater")),
      });
    }
  }

  if (!expanded) {
    return (
      <div className="shrink-0 border-t border-border/80 bg-muted/15 px-5 py-2.5">
        <button
          type="button"
          onClick={() => {
            setExpanded(true);
            window.requestAnimationFrame(() => {
              textareaRef.current?.focus();
            });
          }}
          {...replyIcon.triggerProps}
          className="flex w-full items-center gap-2 rounded-lg border border-border/80 bg-background px-3 py-2 text-left text-xs text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <ReplyIcon
            size={14}
            className="size-3.5 shrink-0"
            {...replyIcon.iconProps}
          />
          <span className="truncate">
            {t("collapsedTrigger", { recipient: recipientLabel })}
          </span>
        </button>
      </div>
    );
  }

  return (
    <section
      aria-label={t("sectionAriaLabel")}
      className="flex max-h-[35svh] shrink-0 flex-col overflow-hidden border-t border-border/80 bg-muted/15 px-5 py-3"
    >
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-border bg-background p-3 shadow-xs">
        <div className="mb-2 flex shrink-0 items-center justify-between gap-2 text-xs text-muted-foreground">
          <span className="min-w-0 truncate">
            {t("replyTo")}
            <span className="font-medium text-foreground">{recipientLabel}</span>
          </span>
          <button
            type="button"
            onClick={() => {
              setExpanded(false);
              if (activeIntentNonce) {
                onConsumeQuickReplyIntent?.(activeIntentNonce);
              }
            }}
            disabled={isSending}
            className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-muted-foreground hover:bg-muted hover:text-foreground disabled:opacity-50"
            aria-label={t("collapseAriaLabel")}
          >
            <ChevronDownIcon className="size-3.5" />
            <span>{t("collapse")}</span>
          </button>
        </div>

        {notice && (
          <div
            role="alert"
            className={cn(
              "mb-2 flex shrink-0 items-start gap-2 rounded-lg border px-2.5 py-2 text-xs leading-5",
              notice.tone === "warning"
                ? "border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300"
                : "border-destructive/40 bg-destructive/10 text-destructive",
            )}
          >
            {notice.tone === "warning" ? (
              <AlertTriangleIcon className="mt-0.5 size-3.5 shrink-0" />
            ) : (
              <AlertCircleIcon className="mt-0.5 size-3.5 shrink-0" />
            )}
            <span>{notice.text}</span>
          </div>
        )}

        <textarea
          ref={textareaRef}
          autoFocus
          aria-label={t("textareaAriaLabel")}
          value={bodyText}
          onChange={(event) => handleBodyChange(event.target.value)}
          onKeyDown={(event) => {
            if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
              event.preventDefault();
              void handleSend();
            }
          }}
          disabled={isSending || loadingDraft}
          rows={3}
          placeholder={
            loadingDraft ? t("loadingDraftPlaceholder") : t("placeholder")
          }
          className="min-h-12 w-full flex-1 resize-none overflow-y-auto rounded-lg border border-input bg-transparent px-3 py-2 text-sm text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40 disabled:cursor-not-allowed disabled:opacity-60"
        />

        <div className="mt-2 flex shrink-0 flex-wrap items-center justify-between gap-2">
          <span
            className={cn(
              "text-[11px]",
              isTooLong ? "font-medium text-destructive" : "text-muted-foreground",
            )}
          >
            {t("charCount", { count: charCount, max: MAX_QUICK_REPLY_CHARS })}
          </span>

          <Button
            type="button"
            size="sm"
            onClick={() => void handleSend()}
            disabled={isSending || loadingDraft || isEmpty || isTooLong}
            {...sendIcon.triggerProps}
            className="gap-1.5"
          >
            {isSending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" />
                <span>{t("sending")}</span>
              </>
            ) : (
              <>
                <SendIcon
                  size={14}
                  className="size-3.5"
                  {...sendIcon.iconProps}
                />
                <span>
                  {confirmationNeeded ? t("confirmResend") : t("sendReply")}
                </span>
              </>
            )}
          </Button>
        </div>
      </div>
    </section>
  );
}
