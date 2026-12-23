import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  BotIcon,
  CheckIcon,
  CopyIcon,
  HistoryIcon,
  MinusIcon,
  PlusIcon,
  SettingsIcon,
  SparklesIcon,
  Trash2Icon,
  UndoIcon,
  XIcon,
} from "@animateicons/react/lucide";
import {
  AlertCircleIcon,
  CheckCircle2Icon,
  Loader2Icon,
  SearchIcon,
  WrenchIcon,
} from "lucide-react";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { subscribeAssistantStream } from "@/hooks/use-daemon-events";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { formatBytes, formatRelativeTime } from "@/lib/format";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import type { PromptAttachmentItem } from "@/components/ai/attachment";
import { Bubble, BubbleContent } from "@/components/ai/bubble";
import {
  ChainOfThought,
  ChainOfThoughtContent,
  ChainOfThoughtHeader,
  ChainOfThoughtStep,
} from "@/components/ai/chain-of-thought";
import { Message, MessageContent } from "@/components/ai/message";
import {
  MessageScroller,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerProvider,
  MessageScrollerScrollButton,
  MessageScrollerViewport,
} from "@/components/ai/message-scroller";
import { PromptInput } from "@/components/ai/prompt-input";
import { Suggestion, Suggestions } from "@/components/ai/suggestion";
import type {
  A2uiSurfaceActionState,
  AssistantBlock,
  AssistantContextSnapshot,
  AssistantMessage,
  AssistantThreadDetail,
  AssistantThreadSummary,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";
import { A2uiSurfaceHost } from "./a2ui-surface-host";
import type { AssistantComposeDraftPrefill } from "./a2ui-tuulik-catalog";
import { AssistantMarkdown } from "./assistant-markdown";
import {
  deriveAssistantRunStatus,
  formatAssistantToolLabel,
  type AssistantRunStatusSnapshot,
} from "./assistant-run-status";
import { applyAssistantStreamEvent } from "./assistant-stream-reducer";

interface SubmittedTurnSnapshot {
  rawPrompt: string;
  attachments: PromptAttachmentItem[];
  threadId: string | null;
  userMessageId: string;
  assistantMessageId: string;
  runId: string | null;
  recalled: boolean;
  reverted: boolean;
  hadSubstantiveOutput: boolean;
}

function stripAttachmentFooter(text: string): string {
  return text.replace(/\n\n\[附加文件\][\s\S]*$/, "").trim();
}

function revokeAttachmentUrls(items: readonly PromptAttachmentItem[]): void {
  for (const item of items) {
    if (item.previewUrl) {
      URL.revokeObjectURL(item.previewUrl);
    }
  }
}

function hasSubstantiveAssistantOutput(message: AssistantMessage | undefined): boolean {
  if (!message) {
    return false;
  }

  if (message.contentText.trim().length > 0) {
    return true;
  }

  return message.blocks.some(
    (block) =>
      block.type === "a2uiSurface" || (block.type === "text" && block.text.trim().length > 0),
  );
}

const LAST_THREAD_STORAGE_KEY = "tuulik.assistantLastThreadId";

const STARTER_PROMPTS: readonly string[] = [
  "总结当前邮件要点",
  "提取行动项与截止时间",
  "检索最近验证码或账单",
  "为当前发件人生成分类规则",
];

const CONTEXT_SUGGESTIONS: readonly string[] = [
  "总结当前邮件",
  "起草回复",
  "提取待办",
  "生成分类规则",
];

const GENERAL_SUGGESTIONS: readonly string[] = [
  "检索今日重要邮件",
  "查看待清理推广邮件",
  "查找最近验证码",
];

type ReasoningStepBlock = Extract<AssistantBlock, { type: "thinking" | "toolCall" }>;

type BlockGroup =
  | { kind: "cot"; key: string; steps: ReasoningStepBlock[] }
  | { kind: "single"; block: Exclude<AssistantBlock, { type: "thinking" | "toolCall" }> };

function groupAssistantBlocks(blocks: readonly AssistantBlock[]): BlockGroup[] {
  const groups: BlockGroup[] = [];

  for (const blk of blocks) {
    if (blk.type === "thinking" || blk.type === "toolCall") {
      const prev = groups[groups.length - 1];

      if (prev && prev.kind === "cot") {
        prev.steps.push(blk);
      } else {
        groups.push({
          kind: "cot",
          key: blk.type === "thinking" ? `cot-${blk.id}` : `cot-${blk.toolCallId}`,
          steps: [blk],
        });
      }
    } else {
      groups.push({ kind: "single", block: blk });
    }
  }

  return groups;
}

const ReasoningChainGroup = React.memo(function ReasoningChainGroup({
  steps,
}: {
  steps: readonly ReasoningStepBlock[];
}) {
  const isRunning = steps.some((step) =>
    step.type === "thinking" ? step.running : step.status === "running",
  );

  const [userOpen, setUserOpen] = React.useState<boolean | null>(null);
  const open = userOpen ?? isRunning;
  const headerLabel = isRunning ? "正在思考与执行工具…" : `已完成 ${steps.length} 个步骤`;

  return (
    <ChainOfThought open={open} onOpenChange={setUserOpen}>
      <ChainOfThoughtHeader label={headerLabel} running={isRunning} />
      <ChainOfThoughtContent>
        {steps.map((step, idx) => {
          const isLast = idx === steps.length - 1;

          if (step.type === "thinking") {
            return (
              <ChainOfThoughtStep
                key={step.id}
                isLast={isLast}
                status={step.running ? "active" : "complete"}
                label={step.running ? "正在思考…" : "思考过程"}
                icon={
                  step.running ? (
                    <Loader2Icon className="size-3 shrink-0 animate-spin" aria-hidden="true" />
                  ) : (
                    <SparklesIcon size={11} className="size-3" aria-hidden="true" />
                  )
                }
              >
                {step.text && (
                  <p className="rounded-md bg-background/70 p-2 text-[11px] leading-relaxed text-muted-foreground whitespace-pre-wrap">
                    {step.text}
                  </p>
                )}
              </ChainOfThoughtStep>
            );
          }

          return (
            <ChainOfThoughtStep
              key={step.toolCallId}
              isLast={isLast}
              status={
                step.status === "running"
                  ? "active"
                  : step.status === "error"
                    ? "error"
                    : "complete"
              }
              label={formatAssistantToolLabel(step.name, step.title)}
              description={step.summary ?? undefined}
              icon={
                step.status === "running" ? (
                  <Loader2Icon className="size-3 shrink-0 animate-spin" aria-hidden="true" />
                ) : step.status === "error" ? (
                  <AlertCircleIcon className="size-3" />
                ) : step.undoToken ? (
                  <WrenchIcon className="size-3" />
                ) : (
                  <CheckCircle2Icon className="size-3 text-emerald-600" />
                )
              }
            />
          );
        })}
      </ChainOfThoughtContent>
    </ChainOfThought>
  );
});

function readStoredLastThreadId(): string | null {
  try {
    const val = window.localStorage.getItem(LAST_THREAD_STORAGE_KEY);

    return val && val.trim().length > 0 ? val.trim() : null;
  } catch {
    return null;
  }
}

function writeStoredLastThreadId(threadId: string | null): void {
  try {
    if (threadId && threadId.trim().length > 0) {
      window.localStorage.setItem(LAST_THREAD_STORAGE_KEY, threadId.trim());
    } else {
      window.localStorage.removeItem(LAST_THREAD_STORAGE_KEY);
    }
  } catch {
    // Ignore storage access errors.
  }
}

interface HistoryThreadRowProps {
  thread: AssistantThreadSummary;
  isActive: boolean;
  onSelect: (threadId: string) => void;
  onDelete: (threadId: string) => void;
}

function HistoryThreadRow({ thread, isActive, onSelect, onDelete }: HistoryThreadRowProps) {
  const trashIcon = useAnimatedIcon({ initial: false, hover: true });

  return (
    <div
      className={`flex items-center justify-between gap-2 rounded-lg border px-3 py-2 text-xs transition-colors ${
        isActive
          ? "border-primary/40 bg-primary/5"
          : "border-transparent hover:border-border/70 hover:bg-muted/60"
      }`}
    >
      <button
        type="button"
        className="min-w-0 flex-1 text-left"
        onClick={() => onSelect(thread.id)}
      >
        <div className="flex items-center justify-between gap-2">
          <span className="truncate font-medium text-foreground">{thread.title}</span>
          <span className="shrink-0 text-[10px] tabular-nums text-muted-foreground">
            {formatRelativeTime(thread.updatedAt)}
          </span>
        </div>
      </button>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              className="shrink-0 text-muted-foreground hover:text-destructive"
              onClick={() => onDelete(thread.id)}
              aria-label="删除对话"
              {...trashIcon.triggerProps}
            />
          }
        >
          <Trash2Icon size={13} className="size-3.5" {...trashIcon.iconProps} />
        </TooltipTrigger>
        <TooltipContent side="left">删除对话</TooltipContent>
      </Tooltip>
    </div>
  );
}

interface UserMessageActionsProps {
  message: AssistantMessage;
  disabled: boolean;
  onRevert: (message: AssistantMessage) => void;
}

function UserMessageActions({ message, disabled, onRevert }: UserMessageActionsProps) {
  const [copied, setCopied] = React.useState(false);
  const resetTimerRef = React.useRef<number | null>(null);
  const copyIcon = useAnimatedIcon({ initial: false, hover: true });
  const undoIcon = useAnimatedIcon({ initial: false, hover: true });

  React.useEffect(() => {
    return () => {
      if (resetTimerRef.current !== null) {
        window.clearTimeout(resetTimerRef.current);
      }
    };
  }, []);

  const handleCopy = React.useCallback(async () => {
    const cleanText = stripAttachmentFooter(message.contentText);

    try {
      await navigator.clipboard?.writeText(cleanText);
      setCopied(true);

      if (resetTimerRef.current !== null) {
        window.clearTimeout(resetTimerRef.current);
      }

      resetTimerRef.current = window.setTimeout(() => {
        resetTimerRef.current = null;
        setCopied(false);
      }, 1500);
    } catch {
      toast.add({ type: "error", title: "复制失败" });
    }
  }, [message.contentText]);

  return (
    <div className="mt-1 flex items-center justify-end gap-1 text-muted-foreground">
      <span className="mr-0.5 text-[11px] tabular-nums">
        {formatRelativeTime(message.createdAt)}
      </span>
      <Tooltip>
        <TooltipTrigger
          render={
            <button
              type="button"
              data-testid={`assistant-copy-user-${message.id}`}
              aria-label="复制消息"
              onClick={() => void handleCopy()}
              className="flex size-5 items-center justify-center rounded transition-colors hover:bg-muted hover:text-foreground"
              {...copyIcon.triggerProps}
            />
          }
        >
          {copied ? (
            <CheckIcon size={12} className="size-3 text-emerald-600" {...copyIcon.iconProps} />
          ) : (
            <CopyIcon size={12} className="size-3" {...copyIcon.iconProps} />
          )}
        </TooltipTrigger>
        <TooltipContent side="top">{copied ? "已复制" : "复制"}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <button
              type="button"
              data-testid={`assistant-revert-user-${message.id}`}
              aria-label="撤回此消息及后续对话"
              disabled={disabled}
              onClick={() => onRevert(message)}
              className="flex size-5 items-center justify-center rounded transition-colors hover:bg-muted hover:text-foreground disabled:pointer-events-none disabled:opacity-40"
              {...undoIcon.triggerProps}
            />
          }
        >
          <UndoIcon size={12} className="size-3" {...undoIcon.iconProps} />
        </TooltipTrigger>
        <TooltipContent side="top">撤回此消息及后续对话</TooltipContent>
      </Tooltip>
    </div>
  );
}

export interface AssistantPanelProps {
  contextSnapshot?: AssistantContextSnapshot | null;
  dockBottomPx?: number;
  open?: boolean;
  onClose: () => void;
  onOpenMessage?: (messageId: string) => void;
  onOpenComposeDraft?: (draft: AssistantComposeDraftPrefill) => void;
  onRunStatusChange?: (status: AssistantRunStatusSnapshot) => void;
  cancelRunRef?: React.MutableRefObject<(() => Promise<void>) | null>;
}

export default function AssistantPanel({
  contextSnapshot,
  dockBottomPx = 32,
  open = true,
  onClose,
  onOpenMessage,
  onOpenComposeDraft,
  onRunStatusChange,
  cancelRunRef,
}: AssistantPanelProps) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const router = useOptionalRouter();

  const [activeThreadId, setActiveThreadId] = React.useState<string | null>(null);
  const [activeThreadTitle, setActiveThreadTitle] = React.useState<string | null>(null);
  const [messages, setMessages] = React.useState<AssistantMessage[]>([]);
  const [draft, setDraft] = React.useState("");
  const [attachments, setAttachments] = React.useState<PromptAttachmentItem[]>([]);
  const [detachedMessageId, setDetachedMessageId] = React.useState<string | null>(null);
  const [activeRunId, setActiveRunId] = React.useState<string | null>(null);
  const [historyPopoverOpen, setHistoryPopoverOpen] = React.useState(false);
  const [historyQuery, setHistoryQuery] = React.useState("");
  const [freshMode, setFreshMode] = React.useState(false);
  const [scrollerResetKey, setScrollerResetKey] = React.useState(0);
  const [revertingMessageId, setRevertingMessageId] = React.useState<string | null>(null);
  const [invalidSurfaceIds, setInvalidSurfaceIds] = React.useState<Set<string>>(() => new Set());

  const handleSurfaceInvalid = React.useCallback((surfaceId: string) => {
    setInvalidSurfaceIds((prev) => {
      if (prev.has(surfaceId)) {
        return prev;
      }

      const next = new Set(prev);
      next.add(surfaceId);

      return next;
    });
  }, []);

  const effectiveHistoryOpen = open && historyPopoverOpen;

  const textareaRef = React.useRef<HTMLTextAreaElement | null>(null);
  const attachmentsRef = React.useRef<PromptAttachmentItem[]>([]);
  const draftRef = React.useRef<string>(draft);
  const openRef = React.useRef<boolean>(open);
  const lastSubmittedTurnRef = React.useRef<SubmittedTurnSnapshot | null>(null);
  const cancelPendingBeforeRunIdRef = React.useRef<boolean>(false);

  React.useEffect(() => {
    attachmentsRef.current = attachments;
  }, [attachments]);

  React.useEffect(() => {
    draftRef.current = draft;
  }, [draft]);

  React.useEffect(() => {
    openRef.current = open;
  }, [open]);

  React.useEffect(() => {
    return () => {
      revokeAttachmentUrls(attachmentsRef.current);

      if (lastSubmittedTurnRef.current) {
        revokeAttachmentUrls(lastSubmittedTurnRef.current.attachments);
        lastSubmittedTurnRef.current = null;
      }
    };
  }, []);

  const handleAddFiles = React.useCallback((files: File[]) => {
    const additions: PromptAttachmentItem[] = files.map((file, idx) => ({
      id: `att-${Date.now()}-${idx}-${Math.random().toString(36).slice(2, 8)}`,
      file,
      name: file.name || "attachment",
      size: file.size,
      mimeType: file.type || "application/octet-stream",
      previewUrl: file.type.startsWith("image/") ? URL.createObjectURL(file) : undefined,
    }));

    setAttachments((prev) => [...prev, ...additions]);
  }, []);

  const handleRemoveAttachment = React.useCallback((id: string) => {
    setAttachments((prev) => {
      const target = prev.find((item) => item.id === id);

      if (target?.previewUrl) {
        URL.revokeObjectURL(target.previewUrl);
      }

      return prev.filter((item) => item.id !== id);
    });
  }, []);

  const clearAttachments = React.useCallback((revokeUrls = true) => {
    setAttachments((prev) => {
      if (revokeUrls) {
        revokeAttachmentUrls(prev);
      }

      return [];
    });
  }, []);

  const focusComposerEnd = React.useCallback((text: string) => {
    if (!openRef.current) {
      return;
    }

    const focus = () => {
      const el = textareaRef.current;

      if (!el) {
        return;
      }

      el.focus();
      const len = text.length;
      el.setSelectionRange(len, len);
    };

    if (typeof window !== "undefined" && window.requestAnimationFrame) {
      window.requestAnimationFrame(focus);
    } else {
      focus();
    }
  }, []);

  const recallPromptToComposer = React.useCallback(
    (text: string, files: readonly PromptAttachmentItem[] = [], forceReplace = false) => {
      const trimmedCurrent = draftRef.current.trim();
      const shouldReplace = forceReplace || trimmedCurrent.length === 0;
      const nextText = shouldReplace ? text : draftRef.current;

      if (shouldReplace) {
        setDraft(text);
        draftRef.current = text;
      }

      if (files.length > 0 && attachmentsRef.current.length === 0) {
        setAttachments([...files]);
      }

      focusComposerEnd(nextText);
    },
    [focusComposerEnd],
  );

  const persistSnapshotSoftRevert = React.useCallback(
    async (snapshot: SubmittedTurnSnapshot) => {
      if (
        snapshot.reverted ||
        snapshot.hadSubstantiveOutput ||
        !snapshot.threadId ||
        snapshot.userMessageId.startsWith("opt-u-") ||
        !transport.revertAssistantMessage
      ) {
        return;
      }

      snapshot.reverted = true;

      try {
        await transport.revertAssistantMessage({
          threadId: snapshot.threadId,
          messageId: snapshot.userMessageId,
        });
        void queryClient.invalidateQueries({ queryKey: ["assistant-threads"] });
        void queryClient.invalidateQueries({ queryKey: ["assistant-thread-auto"] });
      } catch {
        snapshot.reverted = false;
      }
    },
    [queryClient, transport],
  );

  const recallInterruptedTurn = React.useCallback(() => {
    const snapshot = lastSubmittedTurnRef.current;

    if (!snapshot || snapshot.recalled) {
      return null;
    }

    snapshot.recalled = true;
    const filesToRestore = snapshot.attachments;
    snapshot.attachments = [];

    recallPromptToComposer(snapshot.rawPrompt, filesToRestore);

    setMessages((prev) => {
      const targetAssistant = prev.find((m) => m.id === snapshot.assistantMessageId);

      if (hasSubstantiveAssistantOutput(targetAssistant)) {
        snapshot.hadSubstantiveOutput = true;

        return prev.map((m) =>
          m.id === snapshot.assistantMessageId && m.status === "running"
            ? { ...m, status: "cancelled" }
            : m,
        );
      }

      return prev.filter(
        (m) => m.id !== snapshot.userMessageId && m.id !== snapshot.assistantMessageId,
      );
    });

    return snapshot;
  }, [recallPromptToComposer]);

  const pendingEventsRef = React.useRef<
    Map<string, Parameters<Parameters<typeof subscribeAssistantStream>[0]>[0][]>
  >(new Map());

  const messageIdsRef = React.useRef<Set<string>>(new Set());

  const historyIcon = useAnimatedIcon({ initial: true, hover: true });
  const newChatIcon = useAnimatedIcon({ initial: true, hover: true });
  const minimizeIcon = useAnimatedIcon({ initial: true, hover: true });
  const settingsIcon = useAnimatedIcon({ initial: true, hover: true });
  const dismissContextIcon = useAnimatedIcon({ initial: false, hover: true });
  const sparklesIcon = useAnimatedIcon({ initial: true, hover: true });

  const currentMessageId = contextSnapshot?.messageId ?? null;
  const isContextAttached = Boolean(currentMessageId) && detachedMessageId !== currentMessageId;
  const contextSubjectLabel = contextSnapshot?.subject?.trim() || "（无主题）";

  const privacyQuery = useQuery({
    queryKey: ["privacy-settings"],
    queryFn: async () =>
      transport.getPrivacySettings ? transport.getPrivacySettings() : { maskOtpInDisplay: false },
    staleTime: 30_000,
  });

  const maskOtpInDisplay = privacyQuery.data?.maskOtpInDisplay ?? false;

  const threadsQuery = useQuery({
    queryKey: ["assistant-threads"],
    queryFn: async () =>
      transport.listAssistantThreads ? transport.listAssistantThreads({ limit: 50 }) : [],
  });

  // Doubao / Qwen style: derive the most recent / last active session to auto-resume on open.
  const autoTargetThreadId = React.useMemo(() => {
    if (freshMode || activeThreadId !== null || messages.length > 0) {
      return null;
    }

    const list = threadsQuery.data;

    if (!list || list.length === 0) {
      return null;
    }

    const storedId = readStoredLastThreadId();
    const target = (storedId ? list.find((t) => t.id === storedId) : undefined) ?? list[0];

    return target?.id ?? null;
  }, [activeThreadId, freshMode, messages.length, threadsQuery.data]);

  const canGetAssistantThread = Boolean(transport.getAssistantThread !== undefined);

  const autoThreadQuery = useQuery({
    queryKey: ["assistant-thread-auto", autoTargetThreadId],
    enabled: Boolean(autoTargetThreadId) && canGetAssistantThread,
    queryFn: async () => {
      if (!autoTargetThreadId || !transport.getAssistantThread) {
        return null;
      }

      return transport.getAssistantThread(autoTargetThreadId);
    },
    staleTime: 15_000,
  });

  const displayThreadId = activeThreadId ?? autoThreadQuery.data?.thread.id ?? null;
  const displayThreadTitle = activeThreadTitle ?? autoThreadQuery.data?.thread.title ?? null;

  const displayMessages = React.useMemo(
    () =>
      messages.length > 0 || activeThreadId !== null || freshMode
        ? messages
        : (autoThreadQuery.data?.messages ?? []),
    [activeThreadId, autoThreadQuery.data?.messages, freshMode, messages],
  );

  const loadThread = React.useCallback(
    async (threadId: string, closePopover = false) => {
      if (!transport.getAssistantThread) {
        return;
      }

      try {
        const detail: AssistantThreadDetail = await transport.getAssistantThread(threadId);
        setActiveThreadId(detail.thread.id);
        setActiveThreadTitle(detail.thread.title);
        setMessages(detail.messages);
        setFreshMode(false);
        setScrollerResetKey((k) => k + 1);
        writeStoredLastThreadId(detail.thread.id);

        if (closePopover) {
          setHistoryPopoverOpen(false);
        }
      } catch {
        toast.add({ type: "error", title: "加载对话失败" });
      }
    },
    [transport],
  );

  React.useEffect(() => {
    messageIdsRef.current = new Set(displayMessages.map((m) => m.id));
  }, [displayMessages]);

  React.useEffect(() => {
    return subscribeAssistantStream((payload) => {
      if (!messageIdsRef.current.has(payload.messageId)) {
        const queued = pendingEventsRef.current.get(payload.messageId) ?? [];
        queued.push(payload);
        pendingEventsRef.current.set(payload.messageId, queued);

        return;
      }

      setMessages((prev) => applyAssistantStreamEvent(prev, payload));

      if (payload.event.kind === "done" || payload.event.kind === "error") {
        setActiveRunId((cur) => (cur === payload.runId ? null : cur));

        const snapshot = lastSubmittedTurnRef.current;

        if (snapshot && snapshot.assistantMessageId === payload.messageId) {
          if (payload.event.kind === "done" && payload.event.status === "cancelled") {
            const recalledSnap = recallInterruptedTurn();

            if (recalledSnap) {
              void persistSnapshotSoftRevert(recalledSnap);
            }
          } else {
            revokeAttachmentUrls(snapshot.attachments);
            snapshot.attachments = [];
          }
        }

        void queryClient.invalidateQueries({ queryKey: ["assistant-threads"] });
      }
    });
  }, [persistSnapshotSoftRevert, queryClient, recallInterruptedTurn]);

  const sendPrompt = async (rawPrompt: string, includeAttachments = false) => {
    const baseText = rawPrompt.trim();
    const attachedFiles = includeAttachments ? attachments : [];

    if (
      (!baseText && attachedFiles.length === 0) ||
      activeRunId !== null ||
      !transport.sendAssistantMessage
    ) {
      return;
    }

    const attachmentBlock =
      attachedFiles.length > 0
        ? `\n\n[附加文件]\n${attachedFiles
            .map((item) => `- ${item.name} (${formatBytes(item.size)}, ${item.mimeType})`)
            .join("\n")}`
        : "";

    const prompt = `${baseText || "请查看我附加的文件。"}${attachmentBlock}`;

    if (lastSubmittedTurnRef.current) {
      revokeAttachmentUrls(lastSubmittedTurnRef.current.attachments);
    }

    cancelPendingBeforeRunIdRef.current = false;
    setFreshMode(false);
    setDraft("");

    if (attachedFiles.length > 0) {
      // Keep preview object URLs alive inside lastSubmittedTurnRef until the turn finishes or is recalled.
      clearAttachments(false);
    }

    const now = new Date().toISOString();
    const baseThreadId = displayThreadId;
    const baseMessages = displayMessages;
    const attachCtx = isContextAttached;

    const optimisticUserId = `opt-u-${Date.now()}`;

    const optimisticUser: AssistantMessage = {
      id: optimisticUserId,
      threadId: baseThreadId ?? "pending",
      role: "user",
      contentText: prompt,
      blocks: [{ type: "text", id: "u-0", text: prompt }],
      status: "completed",
      contextSnapshot: attachCtx ? (contextSnapshot ?? null) : null,
      createdAt: now,
    };

    const optimisticAssistantId = `opt-a-${Date.now()}`;

    const optimisticAssistant: AssistantMessage = {
      id: optimisticAssistantId,
      threadId: baseThreadId ?? "pending",
      role: "assistant",
      contentText: "",
      blocks: [],
      status: "running",
      createdAt: now,
    };

    lastSubmittedTurnRef.current = {
      rawPrompt: baseText,
      attachments: [...attachedFiles],
      threadId: baseThreadId,
      userMessageId: optimisticUserId,
      assistantMessageId: optimisticAssistantId,
      runId: null,
      recalled: false,
      reverted: false,
      hadSubstantiveOutput: false,
    };

    setActiveThreadId(baseThreadId);
    setActiveThreadTitle(displayThreadTitle ?? prompt.slice(0, 32));
    setMessages([...baseMessages, optimisticUser, optimisticAssistant]);

    try {
      const res = await transport.sendAssistantMessage({
        threadId: baseThreadId,
        prompt,
        attachCurrentContext: attachCtx,
        contextSnapshot: attachCtx ? (contextSnapshot ?? null) : null,
      });

      const snapshot = lastSubmittedTurnRef.current;

      if (snapshot && snapshot.assistantMessageId === optimisticAssistantId) {
        snapshot.threadId = res.threadId;
        snapshot.userMessageId = res.userMessageId;
        snapshot.assistantMessageId = res.assistantMessageId;
        snapshot.runId = res.runId;
      }

      setActiveThreadId(res.threadId);
      writeStoredLastThreadId(res.threadId);

      if (!displayThreadTitle) {
        setActiveThreadTitle(prompt.slice(0, 32));
      }

      if (cancelPendingBeforeRunIdRef.current) {
        cancelPendingBeforeRunIdRef.current = false;
        setActiveRunId(null);
        const recalledSnap = recallInterruptedTurn() ?? snapshot;
        void (async () => {
          try {
            await transport.cancelAssistantRun?.(res.runId);
          } catch {
            // Best-effort cancellation of late-started run.
          }

          if (recalledSnap) {
            await persistSnapshotSoftRevert(recalledSnap);
          }
        })();

        return;
      }

      setActiveRunId(res.runId);
      const buffered = pendingEventsRef.current.get(res.assistantMessageId) ?? [];
      pendingEventsRef.current.delete(res.assistantMessageId);
      setMessages((prev) => {
        let next = prev.map((m) =>
          m.id === optimisticUser.id
            ? { ...m, id: res.userMessageId, threadId: res.threadId }
            : m.id === optimisticAssistantId
              ? { ...m, id: res.assistantMessageId, threadId: res.threadId }
              : m,
        );

        for (const ev of buffered) {
          next = applyAssistantStreamEvent(next, ev);
        }

        return next;
      });

      if (buffered.some((ev) => ev.event.kind === "done" && ev.event.status === "cancelled")) {
        setActiveRunId((cur) => (cur === res.runId ? null : cur));
        const recalledSnap = recallInterruptedTurn();

        if (recalledSnap) {
          void persistSnapshotSoftRevert(recalledSnap);
        }
      } else if (buffered.some((ev) => ev.event.kind === "done" || ev.event.kind === "error")) {
        setActiveRunId((cur) => (cur === res.runId ? null : cur));

        if (snapshot && snapshot.assistantMessageId === res.assistantMessageId) {
          revokeAttachmentUrls(snapshot.attachments);
          snapshot.attachments = [];
        }
      }

      void queryClient.invalidateQueries({ queryKey: ["assistant-threads"] });
    } catch (err) {
      const msg = err instanceof Error ? err.message : "发送失败";
      cancelPendingBeforeRunIdRef.current = false;
      setActiveRunId(null);
      setMessages((prev) =>
        prev.map((m) =>
          m.id === optimisticAssistantId ? { ...m, status: "error", errorMessage: msg } : m,
        ),
      );
    }
  };

  const handleSend = () => sendPrompt(draft, true);

  const handleCancel = React.useCallback(async () => {
    const runId = activeRunId ?? lastSubmittedTurnRef.current?.runId ?? null;

    if (!runId) {
      if (lastSubmittedTurnRef.current && !lastSubmittedTurnRef.current.recalled) {
        cancelPendingBeforeRunIdRef.current = true;
        recallInterruptedTurn();
      }

      return;
    }

    const recalledSnap = recallInterruptedTurn();
    setActiveRunId((cur) => (cur === runId ? null : cur));

    if (transport.cancelAssistantRun) {
      try {
        await transport.cancelAssistantRun(runId);
      } catch {
        toast.add({ type: "error", title: "取消失败" });
      }
    }

    if (recalledSnap) {
      await persistSnapshotSoftRevert(recalledSnap);
    }
  }, [activeRunId, persistSnapshotSoftRevert, recallInterruptedTurn, transport]);

  const handleRevertMessage = React.useCallback(
    async (message: AssistantMessage) => {
      if (revertingMessageId !== null) {
        return;
      }

      setRevertingMessageId(message.id);

      try {
        const snapshot = lastSubmittedTurnRef.current;

        if (snapshot) {
          snapshot.recalled = true;
          snapshot.reverted = true;
          revokeAttachmentUrls(snapshot.attachments);
          snapshot.attachments = [];
        }

        if (activeRunId !== null) {
          const runToCancel = activeRunId;
          setActiveRunId(null);

          try {
            await transport.cancelAssistantRun?.(runToCancel);
          } catch {
            // Proceed with revert even if run already finished.
          }
        }

        const isPersisted =
          Boolean(displayThreadId) &&
          !message.id.startsWith("opt-u-") &&
          transport.revertAssistantMessage !== undefined;

        if (isPersisted && displayThreadId && transport.revertAssistantMessage) {
          const res = await transport.revertAssistantMessage({
            threadId: displayThreadId,
            messageId: message.id,
          });

          setActiveThreadId(res.threadId);
          setMessages(res.messages);
          recallPromptToComposer(stripAttachmentFooter(res.restoredPrompt), [], true);
          void queryClient.invalidateQueries({ queryKey: ["assistant-threads"] });
          void queryClient.invalidateQueries({ queryKey: ["assistant-thread-auto"] });
        } else {
          setMessages((prev) => {
            const idx = prev.findIndex((item) => item.id === message.id);

            return idx >= 0 ? prev.slice(0, idx) : prev;
          });
          recallPromptToComposer(stripAttachmentFooter(message.contentText), [], true);
        }
      } catch {
        toast.add({ type: "error", title: "撤回消息失败" });
      } finally {
        setRevertingMessageId(null);
      }
    },
    [
      activeRunId,
      displayThreadId,
      queryClient,
      recallPromptToComposer,
      revertingMessageId,
      transport,
    ],
  );

  const runStatus = React.useMemo(
    () =>
      deriveAssistantRunStatus({
        activeRunId,
        threadTitle: displayThreadTitle,
        messages: displayMessages,
      }),
    [activeRunId, displayMessages, displayThreadTitle],
  );

  React.useEffect(() => {
    if (cancelRunRef) {
      cancelRunRef.current = handleCancel;
    }
  }, [cancelRunRef, handleCancel]);

  React.useEffect(() => {
    onRunStatusChange?.(runStatus);
  }, [onRunStatusChange, runStatus]);

  const handleNewThread = () => {
    setFreshMode(true);
    setActiveThreadId(null);
    setActiveThreadTitle(null);
    setMessages([]);
    setActiveRunId(null);
    setHistoryPopoverOpen(false);
    setScrollerResetKey((k) => k + 1);
    writeStoredLastThreadId(null);
  };

  const handleDeleteThread = async (threadId: string) => {
    if (!transport.deleteAssistantThread) {
      return;
    }

    await transport.deleteAssistantThread(threadId);

    if (displayThreadId === threadId) {
      handleNewThread();
    }

    if (readStoredLastThreadId() === threadId) {
      writeStoredLastThreadId(null);
    }

    void queryClient.invalidateQueries({ queryKey: ["assistant-threads"] });
  };

  const filteredThreads = React.useMemo(() => {
    const list = threadsQuery.data ?? [];
    const q = historyQuery.trim().toLowerCase();

    if (!q) {
      return list;
    }

    return list.filter((thr) => thr.title.toLowerCase().includes(q));
  }, [threadsQuery.data, historyQuery]);

  const handleSurfaceActionStateChange = React.useCallback(
    (messageId: string, surfaceId: string, nextState: A2uiSurfaceActionState) => {
      setMessages((prev) => {
        if (prev.length === 0) {
          return prev;
        }

        return prev.map((msg) => {
          if (msg.id !== messageId) {
            return msg;
          }

          return {
            ...msg,
            blocks: msg.blocks.map((block) =>
              block.type === "a2uiSurface" && block.surfaceId === surfaceId
                ? { ...block, actionState: nextState }
                : block,
            ),
          };
        });
      });
    },
    [],
  );

  const renderGroupedBlocks = (
    messageId: string,
    blocks: readonly AssistantBlock[],
    turnStatus: AssistantMessage["status"],
  ) =>
    groupAssistantBlocks(blocks).map((group) => {
      if (group.kind === "cot") {
        if (turnStatus !== "running") {
          return null;
        }

        return <ReasoningChainGroup key={group.key} steps={group.steps} />;
      }

      if (group.block.type === "a2uiSurface") {
        const currentSurfaceId = group.block.surfaceId;

        return (
          <A2uiSurfaceHost
            key={`${messageId}:${currentSurfaceId}`}
            assistantMessageId={messageId}
            surfaceId={currentSurfaceId}
            messages={group.block.messages}
            initialActionState={group.block.actionState ?? null}
            onActionStateChange={(nextState) =>
              handleSurfaceActionStateChange(messageId, currentSurfaceId, nextState)
            }
            maskOtpInDisplay={maskOtpInDisplay}
            onOpenMessage={onOpenMessage}
            onOpenComposeDraft={onOpenComposeDraft}
            onRenderInvalid={handleSurfaceInvalid}
            onRequestAiRepair={(repairPrompt) => {
              if (activeRunId === null) {
                void sendPrompt(repairPrompt, false);
              }
            }}
          />
        );
      }

      return (
        <div key={group.block.id}>
          <AssistantMarkdown content={group.block.text} maskOtpInDisplay={maskOtpInDisplay} />
        </div>
      );
    });

  return (
    <div
      data-testid="assistant-dock-panel"
      data-tour="assistant-dock-panel"
      style={{ bottom: `${dockBottomPx}px` }}
      aria-hidden={!open}
      className={`fixed right-4 z-40 h-[520px] w-[380px] max-w-[calc(100vw-2rem)] max-h-[calc(100vh-4rem)] flex-col overflow-hidden rounded-2xl border border-border bg-background shadow-2xl ${
        open ? "flex" : "hidden"
      }`}
    >
      <div className="flex items-center justify-between gap-2 border-b border-border px-3 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <BotIcon size={16} className="size-4 shrink-0 text-primary" aria-hidden="true" />
          <span className="truncate text-sm font-semibold">
            {displayThreadTitle ?? "AI 小助手"}
          </span>
        </div>
        <div className="flex shrink-0 items-center gap-0.5">
          <Popover open={effectiveHistoryOpen} onOpenChange={setHistoryPopoverOpen}>
            <Tooltip open={effectiveHistoryOpen ? false : undefined}>
              <PopoverTrigger
                render={
                  <TooltipTrigger
                    render={
                      <Button
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        aria-label="历史对话"
                        data-testid="assistant-history-btn"
                        {...historyIcon.triggerProps}
                      />
                    }
                  />
                }
              >
                <HistoryIcon size={14} className="size-3.5" {...historyIcon.iconProps} />
              </PopoverTrigger>
              <TooltipContent side="bottom">历史对话</TooltipContent>
            </Tooltip>
            <PopoverContent
              side="bottom"
              align="end"
              sideOffset={6}
              className="w-72 p-2.5"
              data-testid="assistant-history-popover"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 text-xs font-semibold text-foreground">
                  <HistoryIcon size={13} className="size-3.5 text-primary" aria-hidden="true" />
                  <span>历史对话</span>
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="xs"
                  className="h-6 gap-1 px-1.5 text-[11px]"
                  onClick={handleNewThread}
                >
                  <PlusIcon size={12} className="size-3" aria-hidden="true" />
                  <span>新建</span>
                </Button>
              </div>
              <div className="relative">
                <SearchIcon
                  className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground"
                  aria-hidden="true"
                />
                <Input
                  value={historyQuery}
                  onChange={(e) => setHistoryQuery(e.target.value)}
                  placeholder="搜索历史对话标题…"
                  className="h-8 pl-8 text-xs"
                />
              </div>
              <div className="max-h-64 space-y-1 overflow-y-auto pr-0.5">
                {filteredThreads.length === 0 ? (
                  <p className="py-6 text-center text-xs text-muted-foreground">
                    {historyQuery.trim() ? "没有匹配的对话记录" : "暂无历史对话"}
                  </p>
                ) : (
                  filteredThreads.map((thr) => (
                    <HistoryThreadRow
                      key={thr.id}
                      thread={thr}
                      isActive={thr.id === displayThreadId}
                      onSelect={(id) => void loadThread(id, true)}
                      onDelete={(id) => void handleDeleteThread(id)}
                    />
                  ))
                )}
              </div>
            </PopoverContent>
          </Popover>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  onClick={handleNewThread}
                  aria-label="新建对话"
                  data-testid="assistant-new-chat-btn"
                  {...newChatIcon.triggerProps}
                />
              }
            >
              <PlusIcon size={14} className="size-3.5" {...newChatIcon.iconProps} />
            </TooltipTrigger>
            <TooltipContent side="bottom">新建对话</TooltipContent>
          </Tooltip>
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  onClick={onClose}
                  aria-label="收起小助手"
                  data-testid="assistant-close-btn"
                  {...minimizeIcon.triggerProps}
                />
              }
            >
              <MinusIcon size={14} className="size-3.5" {...minimizeIcon.iconProps} />
            </TooltipTrigger>
            <TooltipContent side="bottom">收起小助手</TooltipContent>
          </Tooltip>
        </div>
      </div>

      <div className="flex-1 min-h-0 px-3 py-2">
        <MessageScrollerProvider key={scrollerResetKey} autoScroll defaultScrollPosition="end">
          <MessageScroller>
            <MessageScrollerViewport>
              <MessageScrollerContent className="gap-3 pb-2">
                {displayMessages.length === 0 ? (
                  <div
                    className="flex h-full flex-col items-center justify-center gap-3 px-2 py-8 text-center"
                    {...sparklesIcon.triggerProps}
                  >
                    <div className="flex size-10 items-center justify-center rounded-full border border-border/70 bg-muted/40">
                      <SparklesIcon
                        size={20}
                        className="size-5 text-primary/80"
                        {...sparklesIcon.iconProps}
                      />
                    </div>
                    <div className="space-y-1">
                      <p className="text-xs font-medium text-foreground">有什么可以帮你处理？</p>
                      <p className="text-[11px] text-muted-foreground">
                        可总结当前邮件、检索历史信件、规划清理或生成分类规则。
                      </p>
                    </div>
                    <div className="flex w-full flex-wrap justify-center gap-1.5 pt-1">
                      {STARTER_PROMPTS.map((promptText) => (
                        <button
                          key={promptText}
                          type="button"
                          disabled={!transport.sendAssistantMessage || activeRunId !== null}
                          onClick={() => void sendPrompt(promptText)}
                          className="rounded-full border border-border bg-muted/40 px-2.5 py-1 text-[11px] text-foreground transition-colors hover:border-primary/40 hover:bg-accent disabled:opacity-50"
                        >
                          {promptText}
                        </button>
                      ))}
                    </div>
                  </div>
                ) : (
                  displayMessages.map((m) => (
                    <MessageScrollerItem key={m.id}>
                      <Message align={m.role === "user" ? "end" : "start"}>
                        <MessageContent>
                          {m.role === "user" ? (
                            <div className="flex flex-col items-end">
                              <Bubble align="end" variant="default">
                                <BubbleContent>{m.contentText}</BubbleContent>
                              </Bubble>
                              <UserMessageActions
                                message={m}
                                disabled={revertingMessageId === m.id}
                                onRevert={(msg) => void handleRevertMessage(msg)}
                              />
                            </div>
                          ) : (
                            <div className="space-y-2">
                              {renderGroupedBlocks(m.id, m.blocks, m.status)}
                              {(() => {
                                const hasTextBlock = m.blocks.some(
                                  (b) => b.type === "text" && b.text.trim().length > 0,
                                );

                                const surfaceBlocks = m.blocks.filter(
                                  (b) => b.type === "a2uiSurface",
                                );

                                const allSurfacesInvalid =
                                  surfaceBlocks.length > 0 &&
                                  surfaceBlocks.every(
                                    (b) =>
                                      b.type === "a2uiSurface" &&
                                      invalidSurfaceIds.has(b.surfaceId),
                                  );

                                if (
                                  m.status === "completed" &&
                                  !hasTextBlock &&
                                  !m.contentText.trim() &&
                                  allSurfacesInvalid &&
                                  surfaceBlocks.length === 0
                                ) {
                                  return (
                                    <p className="text-xs text-muted-foreground">
                                      卡片内容暂无法展示，请让我以文字形式列出
                                    </p>
                                  );
                                }

                                return null;
                              })()}
                              {m.blocks.length === 0 && m.contentText && (
                                <Bubble variant="muted">
                                  <BubbleContent>
                                    <AssistantMarkdown
                                      content={m.contentText}
                                      maskOtpInDisplay={maskOtpInDisplay}
                                    />
                                  </BubbleContent>
                                </Bubble>
                              )}
                              {m.status === "running" && m.blocks.length === 0 && (
                                <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                                  <Loader2Icon
                                    className="size-3 shrink-0 animate-spin"
                                    aria-hidden="true"
                                  />
                                  <span>正在连接 AI 引擎…</span>
                                </div>
                              )}
                              {m.status === "cancelled" && (
                                <div className="flex items-center gap-2">
                                  <span className="text-[11px] text-muted-foreground">已取消</span>
                                </div>
                              )}
                              {m.status === "error" && (
                                <div className="rounded-lg border border-destructive/30 bg-destructive/5 p-2.5 text-xs text-destructive space-y-1.5">
                                  <p>{m.errorMessage ?? "执行失败"}</p>
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    <Tooltip>
                                      <TooltipTrigger
                                        render={
                                          <Button
                                            type="button"
                                            size="xs"
                                            variant="outline"
                                            onClick={() => {
                                              void router?.navigate({
                                                to: "/settings",
                                                search: { tab: "ai" },
                                              });
                                            }}
                                            {...settingsIcon.triggerProps}
                                          />
                                        }
                                      >
                                        <SettingsIcon
                                          size={12}
                                          className="size-3"
                                          {...settingsIcon.iconProps}
                                        />
                                        <span>前往 AI 引擎设置</span>
                                      </TooltipTrigger>
                                      <TooltipContent side="top">前往 AI 引擎设置</TooltipContent>
                                    </Tooltip>
                                  </div>
                                </div>
                              )}
                            </div>
                          )}
                        </MessageContent>
                      </Message>
                    </MessageScrollerItem>
                  ))
                )}
              </MessageScrollerContent>
            </MessageScrollerViewport>
            <MessageScrollerScrollButton />
          </MessageScroller>
        </MessageScrollerProvider>
      </div>

      <div className="border-t border-border p-2.5 space-y-2">
        {isContextAttached && (
          <div className="flex min-w-0 items-center justify-between gap-2 rounded-md bg-muted/60 px-2 py-1 text-[11px] text-muted-foreground">
            <Tooltip>
              <TooltipTrigger
                render={
                  <span
                    data-testid="assistant-context-pill"
                    className="min-w-0 flex-1 truncate overflow-hidden text-ellipsis whitespace-nowrap"
                  />
                }
              >
                当前邮件：{contextSubjectLabel}
              </TooltipTrigger>
              <TooltipContent side="top" className="max-w-xs break-words">
                {contextSubjectLabel}
              </TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger
                render={
                  <button
                    type="button"
                    onClick={() => setDetachedMessageId(currentMessageId)}
                    className="shrink-0 rounded-sm p-0.5 transition-colors hover:bg-background hover:text-foreground"
                    aria-label="移除当前邮件上下文"
                    {...dismissContextIcon.triggerProps}
                  />
                }
              >
                <XIcon size={12} className="size-3" {...dismissContextIcon.iconProps} />
              </TooltipTrigger>
              <TooltipContent side="top">移除当前邮件上下文</TooltipContent>
            </Tooltip>
          </div>
        )}
        {activeRunId === null && (
          <Suggestions>
            {(isContextAttached ? CONTEXT_SUGGESTIONS : GENERAL_SUGGESTIONS).map((item) => (
              <Suggestion
                key={item}
                suggestion={item}
                disabled={!transport.sendAssistantMessage}
                onSelect={(text) => void sendPrompt(text)}
              />
            ))}
          </Suggestions>
        )}
        <PromptInput
          textareaRef={textareaRef}
          value={draft}
          onChange={setDraft}
          onSubmit={() => void handleSend()}
          onCancel={() => void handleCancel()}
          isRunning={activeRunId !== null}
          attachments={attachments}
          onAddFiles={handleAddFiles}
          onRemoveAttachment={handleRemoveAttachment}
          showModelControls={false}
        />
      </div>
    </div>
  );
}
