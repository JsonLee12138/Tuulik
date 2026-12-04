import { useEffect, useRef, useState } from "react";
import {
  AlertCircleIcon,
  AlertTriangleIcon,
  ChevronDownIcon,
  Loader2Icon,
  ReplyIcon,
  SendIcon,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import { toast } from "@/components/ui/toast";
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
                text: "回复可能已发出，建议核对已发送邮件后再决定是否重发",
              });
            } else {
              setConfirmationNeeded(false);
              setNotice({
                tone: "error",
                text: formatQuickReplyError(
                  draft.errorMessage,
                  "上次回复未能发出，请核对草稿后重试",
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
            text: formatQuickReplyError(error, "读取失败草稿异常，请手动输入重发"),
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
  }, [matchesIntent, onConsumeQuickReplyIntent, quickReplyIntent, transport]);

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
      setNotice({ tone: "error", text: "请输入回复内容" });
      textareaRef.current?.focus();
      return;
    }
    if (isTooLong) {
      setNotice({
        tone: "error",
        text: "回复内容过长，请控制在 4000 字以内",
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
          text: "回复可能已发出，建议核对已发送邮件后再决定是否重发",
        });
      } else {
        setConfirmationNeeded(false);
        setNotice({
          tone: "error",
          text: formatQuickReplyError(
            result.errorMessage,
            "回复发送失败，请检查草稿后重试",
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
        text: formatQuickReplyError(error, "回复发送失败，请稍后重试"),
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
          className="flex w-full items-center gap-2 rounded-lg border border-border/80 bg-background px-3 py-2 text-left text-xs text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <ReplyIcon className="size-3.5 shrink-0" />
          <span className="truncate">快速回复 {recipientLabel}…</span>
        </button>
      </div>
    );
  }

  return (
    <section
      aria-label="快速回复撰写区"
      className="shrink-0 border-t border-border/80 bg-muted/15 px-5 py-3"
    >
      <div className="rounded-xl border border-border bg-background p-3 shadow-xs">
        <div className="mb-2 flex items-center justify-between gap-2 text-xs text-muted-foreground">
          <span className="min-w-0 truncate">
            回复给：<span className="font-medium text-foreground">{recipientLabel}</span>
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
            aria-label="收起快速回复"
          >
            <ChevronDownIcon className="size-3.5" />
            <span>收起</span>
          </button>
        </div>

        {notice && (
          <div
            role="alert"
            className={cn(
              "mb-2 flex items-start gap-2 rounded-lg border px-2.5 py-2 text-xs leading-5",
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
          aria-label="快速回复正文"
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
          placeholder={loadingDraft ? "正在加载草稿…" : "输入快速回复内容（⌘/Ctrl + Enter 发送）"}
          className="w-full resize-y rounded-lg border border-input bg-transparent px-3 py-2 text-sm text-foreground placeholder:text-muted-foreground focus-visible:border-ring focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/40 disabled:cursor-not-allowed disabled:opacity-60"
        />

        <div className="mt-2 flex items-center justify-between gap-2">
          <span
            className={cn(
              "text-[11px]",
              isTooLong ? "font-medium text-destructive" : "text-muted-foreground",
            )}
          >
            {charCount} / {MAX_QUICK_REPLY_CHARS} 字
          </span>

          <Button
            type="button"
            size="sm"
            onClick={() => void handleSend()}
            disabled={isSending || loadingDraft || isEmpty || isTooLong}
            className="gap-1.5"
          >
            {isSending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" />
                <span>发送中…</span>
              </>
            ) : (
              <>
                <SendIcon className="size-3.5" />
                <span>{confirmationNeeded ? "确认后重发" : "发送回复"}</span>
              </>
            )}
          </Button>
        </div>
      </div>
    </section>
  );
}
