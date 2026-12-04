import {
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactElement,
} from "react";
import {
  AlertTriangleIcon,
  BellIcon,
  BellOffIcon,
  BellRingIcon,
  CheckIcon,
  Loader2Icon,
  SparklesIcon,
  TagIcon,
  XIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverDescription,
  PopoverHeader,
  PopoverTitle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import {
  TRIAGE_SCOPE_OPTIONS,
  getCategoryDotClass,
  getUrgencyMeta,
  isUrgencyLevel,
} from "@/lib/format";
import { cn } from "@/lib/utils";
import {
  useDeleteRule,
  useMarkMessageTriage,
} from "@/services/queries/ai-settings";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  CategorySummary,
  TriageMarkScope,
  UrgencyLevel,
} from "@/services/transport";

export interface TriageTargetMessage {
  id: string;
  subject: string;
  fromName: string | null;
  fromEmail: string;
  categoryId: string;
  urgency: string;
}

export interface MarkTriagePopoverProps {
  message: TriageTargetMessage;
  categories: CategorySummary[];
  trigger: ReactElement;
  align?: "start" | "center" | "end";
  side?: "top" | "bottom" | "left" | "right";
}

interface MultiPurposeWarningState {
  warning: string;
  createdRuleId: string | null;
  toastId: string;
}

interface TriageBaseline {
  categoryId: string;
  urgency: UrgencyLevel | null;
}

const URGENCY_CHOICES: ReadonlyArray<{
  value: UrgencyLevel | null;
  label: string;
  subLabel: string;
  icon: typeof BellRingIcon;
}> = [
  {
    value: "instant",
    label: "Instant",
    subLabel: "立刻通知",
    icon: BellRingIcon,
  },
  {
    value: "digest",
    label: "Digest",
    subLabel: "合并摘要",
    icon: BellIcon,
  },
  {
    value: "silent",
    label: "Silent",
    subLabel: "完全静默",
    icon: BellOffIcon,
  },
  {
    value: null,
    label: "跟随分类默认",
    subLabel: "使用目标分类策略",
    icon: TagIcon,
  },
];

function formatUrgencyDisplay(
  urgency: UrgencyLevel | null,
  categoryDefault?: UrgencyLevel,
): string {
  if (urgency === null) {
    if (categoryDefault) {
      const meta = getUrgencyMeta(categoryDefault);
      return `跟随分类默认（${meta.shortLabel}）`;
    }
    return "跟随分类默认";
  }
  const meta = getUrgencyMeta(urgency);
  return `${meta.shortLabel} · ${meta.zhLabel}`;
}

function handleRadioGroupKeyDown<T>(
  event: KeyboardEvent<HTMLDivElement>,
  values: ReadonlyArray<T>,
  currentIndex: number,
  onSelect: (value: T) => void,
) {
  if (values.length === 0) {
    return;
  }
  const baseIndex = currentIndex >= 0 ? currentIndex : 0;
  let nextIndex: number | null = null;

  switch (event.key) {
    case "ArrowDown":
    case "ArrowRight":
      nextIndex = (baseIndex + 1) % values.length;
      break;
    case "ArrowUp":
    case "ArrowLeft":
      nextIndex = (baseIndex - 1 + values.length) % values.length;
      break;
    case "Home":
      nextIndex = 0;
      break;
    case "End":
      nextIndex = values.length - 1;
      break;
    default:
      return;
  }

  event.preventDefault();
  const nextValue = values[nextIndex];
  if (nextValue === undefined) {
    return;
  }
  onSelect(nextValue);

  const radios = event.currentTarget.querySelectorAll<HTMLButtonElement>(
    '[role="radio"]',
  );
  radios[nextIndex]?.focus();
}

export function MarkTriagePopover({
  message,
  categories,
  trigger,
  align = "end",
  side = "bottom",
}: MarkTriagePopoverProps) {
  const baseId = useId();
  const markTriageMutation = useMarkMessageTriage();
  const deleteRuleMutation = useDeleteRule();

  const initialUrgency = isUrgencyLevel(message.urgency) ? message.urgency : null;

  const [open, setOpen] = useState(false);
  const [trackedMessageId, setTrackedMessageId] = useState(message.id);
  const [categoryId, setCategoryId] = useState(message.categoryId);
  const [urgency, setUrgency] = useState<UrgencyLevel | null>(initialUrgency);
  const [scope, setScope] = useState<TriageMarkScope>("singleMessage");
  const [userNote, setUserNote] = useState("");
  const [submitError, setSubmitError] = useState<string | null>(null);
  const [warningState, setWarningState] = useState<MultiPurposeWarningState | null>(
    null,
  );
  const [switchingToSemantic, setSwitchingToSemantic] = useState(false);

  const noteTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const activeMessageIdRef = useRef(message.id);
  const submitSeqRef = useRef(0);
  const sessionBaselineRef = useRef<TriageBaseline>({
    categoryId: message.categoryId,
    urgency: initialUrgency,
  });

  if (trackedMessageId !== message.id) {
    setTrackedMessageId(message.id);
    setOpen(false);
    setCategoryId(message.categoryId);
    setUrgency(initialUrgency);
    setScope("singleMessage");
    setUserNote("");
    setSubmitError(null);
    setWarningState(null);
    setSwitchingToSemantic(false);
  }

  useEffect(() => {
    activeMessageIdRef.current = message.id;
    submitSeqRef.current += 1;
  }, [message.id]);

  const resetFormFromMessage = () => {
    const resolvedUrgency = isUrgencyLevel(message.urgency) ? message.urgency : null;
    sessionBaselineRef.current = {
      categoryId: message.categoryId,
      urgency: resolvedUrgency,
    };
    setCategoryId(message.categoryId);
    setUrgency(resolvedUrgency);
    setScope("singleMessage");
    setUserNote("");
    setSubmitError(null);
    setWarningState(null);
    setSwitchingToSemantic(false);
  };

  const handleOpenChange = (nextOpen: boolean) => {
    submitSeqRef.current += 1;
    if (nextOpen) {
      resetFormFromMessage();
    } else {
      setWarningState(null);
      setSubmitError(null);
      setSwitchingToSemantic(false);
    }
    setOpen(nextOpen);
  };

  const selectedCategory =
    categories.find((cat) => cat.id === categoryId) ?? categories[0];

  const handleSwitchToSemanticMemory = async () => {
    if (!warningState || switchingToSemantic) {
      return;
    }
    const targetMessageId = message.id;
    const seq = submitSeqRef.current + 1;
    submitSeqRef.current = seq;
    setSwitchingToSemantic(true);
    setSubmitError(null);
    try {
      toast.close(warningState.toastId);
      if (warningState.createdRuleId) {
        await deleteRuleMutation.mutateAsync({
          ruleId: warningState.createdRuleId,
        });
      }
      if (
        activeMessageIdRef.current !== targetMessageId ||
        submitSeqRef.current !== seq
      ) {
        return;
      }
      setScope("semanticMemory");
      setWarningState(null);
      requestAnimationFrame(() => {
        if (activeMessageIdRef.current === targetMessageId) {
          noteTextareaRef.current?.focus();
        }
      });
    } catch (error) {
      if (
        activeMessageIdRef.current !== targetMessageId ||
        submitSeqRef.current !== seq
      ) {
        return;
      }
      setSubmitError(
        sanitizeCredentialError(
          error,
          undefined,
          "撤回刚创建的硬规则失败，请稍后在「规则与 AI 记忆」中手动删除",
        ),
      );
    } finally {
      if (
        activeMessageIdRef.current === targetMessageId &&
        submitSeqRef.current === seq
      ) {
        setSwitchingToSemantic(false);
      }
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (markTriageMutation.isPending) {
      return;
    }

    const submittedMessageId = message.id;
    const effectiveCategoryId = categoryId || categories[0]?.id || message.categoryId;
    const baseline: TriageBaseline = { ...sessionBaselineRef.current };
    const seq = submitSeqRef.current + 1;
    submitSeqRef.current = seq;

    setSubmitError(null);
    setWarningState(null);

    try {
      const result = await markTriageMutation.mutateAsync({
        messageId: submittedMessageId,
        categoryId: effectiveCategoryId,
        urgency,
        scope,
        userNote: scope === "semanticMemory" ? userNote.trim() || null : null,
      });

      const isStaleSession =
        activeMessageIdRef.current !== submittedMessageId ||
        submitSeqRef.current !== seq;

      const targetCat = categories.find((cat) => cat.id === result.categoryId);
      const targetCatName = targetCat?.name ?? result.categoryId;
      const urgencyText = formatUrgencyDisplay(
        result.urgency,
        targetCat?.defaultUrgency,
      );
      const scopeLabel =
        TRIAGE_SCOPE_OPTIONS.find((item) => item.value === result.scope)?.label ??
        result.scope;

      const createdArtifactId = result.createdRuleId ?? result.createdMemoryId;
      let undone = false;
      const toastId = toast.add({
        type: "success",
        title: `已调整为「${targetCatName}」`,
        description: `提醒方式：${urgencyText} · 范围：${scopeLabel}`,
        timeout: 8000,
        actionProps: {
          children: "撤销",
          onClick: () => {
            if (undone) {
              return;
            }
            undone = true;
            toast.close(toastId);
            void (async () => {
              try {
                if (createdArtifactId) {
                  await deleteRuleMutation.mutateAsync({
                    ruleId: createdArtifactId,
                  });
                }
                await markTriageMutation.mutateAsync({
                  messageId: submittedMessageId,
                  categoryId: baseline.categoryId,
                  urgency: baseline.urgency,
                  scope: "singleMessage",
                  userNote: null,
                });
                toast.add({
                  type: "info",
                  title: "已撤销分类与提醒调整",
                  description: result.createdRuleId
                    ? "已删除刚创建的 L0 规则并恢复原邮件状态。"
                    : result.createdMemoryId
                      ? "已删除刚创建的 AI 语义纠错记忆并恢复原邮件状态。"
                      : "已恢复原邮件分类与提醒方式。",
                });
              } catch (undoError) {
                toast.add({
                  type: "error",
                  title: "撤销失败",
                  description: sanitizeCredentialError(
                    undoError,
                    undefined,
                    "无法撤销本次调整，请稍后重试。",
                  ),
                });
              }
            })();
          },
        },
      });

      if (isStaleSession) {
        return;
      }

      if (result.multiPurposeSenderWarning) {
        // Keep the pre-session baseline intact so switching to semanticMemory and undoing rolls back cleanly.
        sessionBaselineRef.current = baseline;
        setWarningState({
          warning: result.multiPurposeSenderWarning,
          createdRuleId: result.createdRuleId,
          toastId,
        });
      } else {
        setOpen(false);
      }
    } catch (error) {
      if (
        activeMessageIdRef.current !== submittedMessageId ||
        submitSeqRef.current !== seq
      ) {
        return;
      }
      setSubmitError(
        sanitizeCredentialError(error, undefined, "调整分类与提醒方式失败，请稍后重试"),
      );
    }
  };

  const noteFieldId = `${baseId}-user-note`;

  const categoryValues = categories.map((cat) => cat.id);
  const selectedCategoryIdx = categoryValues.indexOf(categoryId);
  const focusableCategoryIdx = selectedCategoryIdx >= 0 ? selectedCategoryIdx : 0;

  const urgencyValues = URGENCY_CHOICES.map((choice) => choice.value);
  const selectedUrgencyIdx = urgencyValues.indexOf(urgency);
  const focusableUrgencyIdx = selectedUrgencyIdx >= 0 ? selectedUrgencyIdx : 0;

  const scopeValues = TRIAGE_SCOPE_OPTIONS.map((option) => option.value);
  const selectedScopeIdx = scopeValues.indexOf(scope);
  const focusableScopeIdx = selectedScopeIdx >= 0 ? selectedScopeIdx : 0;

  return (
    <Popover open={open} onOpenChange={handleOpenChange}>
      <PopoverTrigger render={trigger} />
      <PopoverContent
        align={align}
        side={side}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => event.stopPropagation()}
        className="max-h-[min(82svh,36rem)] w-[min(23.5rem,calc(100vw-1.5rem))] overflow-y-auto p-4"
      >
        <PopoverHeader className="pr-6">
          <div className="flex items-center gap-1.5">
            <TagIcon className="size-3.5 text-foreground" aria-hidden="true" />
            <PopoverTitle>调整分类与提醒方式</PopoverTitle>
          </div>
          <PopoverDescription className="truncate">
            {message.fromName?.trim()
              ? `${message.fromName.trim()} <${message.fromEmail}>`
              : message.fromEmail}
          </PopoverDescription>
        </PopoverHeader>

        <Button
          type="button"
          variant="ghost"
          size="icon-xs"
          aria-label="关闭分类标记浮层"
          onClick={() => handleOpenChange(false)}
          className="absolute top-3 right-3 text-muted-foreground hover:text-foreground"
        >
          <XIcon className="size-3.5" aria-hidden="true" />
        </Button>

        {warningState && (
          <Alert
            role="alert"
            className="border-amber-500/40 bg-amber-500/10 text-amber-950 dark:border-amber-400/35 dark:bg-amber-400/10 dark:text-amber-100"
          >
            <AlertTriangleIcon className="size-4 text-amber-600 dark:text-amber-300" />
            <AlertTitle className="text-xs font-semibold">
              多用途发件人保护提醒
            </AlertTitle>
            <AlertDescription className="mt-1 space-y-2.5 text-xs leading-relaxed text-amber-900/90 dark:text-amber-100/90">
              <p>{warningState.warning}</p>
              <div className="flex flex-wrap items-center gap-1.5">
                <Button
                  type="button"
                  size="xs"
                  variant="default"
                  disabled={switchingToSemantic}
                  onClick={() => void handleSwitchToSemanticMemory()}
                  className="h-7 gap-1 px-2 text-[11px]"
                >
                  {switchingToSemantic ? (
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <SparklesIcon className="size-3" aria-hidden="true" />
                  )}
                  改用「教给 AI 记住此类语义」
                </Button>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={switchingToSemantic}
                  onClick={() => handleOpenChange(false)}
                  className="h-7 bg-background/80 px-2 text-[11px]"
                >
                  保留并关闭
                </Button>
              </div>
            </AlertDescription>
          </Alert>
        )}

        {submitError && (
          <Alert variant="destructive" className="py-2.5">
            <AlertTitle className="text-xs">提交失败</AlertTitle>
            <AlertDescription className="text-xs">{submitError}</AlertDescription>
          </Alert>
        )}

        <form onSubmit={handleSubmit} className="space-y-3.5">
          {/* 1. Target Category */}
          <fieldset className="space-y-1.5">
            <legend className="text-xs font-medium text-foreground">
              目标分类
            </legend>
            {categories.length === 0 ? (
              <p className="rounded-md border border-dashed border-border px-2.5 py-2 text-xs text-muted-foreground">
                暂无可用分类，请稍后重试。
              </p>
            ) : (
              <div
                role="radiogroup"
                aria-label="选择目标分类"
                onKeyDown={(event) =>
                  handleRadioGroupKeyDown(
                    event,
                    categoryValues,
                    selectedCategoryIdx,
                    setCategoryId,
                  )
                }
                className="grid grid-cols-2 gap-1.5"
              >
                {categories.map((cat, index) => {
                  const isSelected = categoryId === cat.id;
                  return (
                    <button
                      key={cat.id}
                      type="button"
                      role="radio"
                      aria-checked={isSelected}
                      tabIndex={index === focusableCategoryIdx ? 0 : -1}
                      onClick={() => setCategoryId(cat.id)}
                      className={cn(
                        "flex min-w-0 items-center justify-between gap-1.5 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                        isSelected
                          ? "border-foreground bg-muted/70 font-medium text-foreground"
                          : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-1.5">
                        <span
                          aria-hidden="true"
                          className={cn(
                            "size-2 shrink-0 rounded-full",
                            getCategoryDotClass(cat.colorToken),
                          )}
                        />
                        <span className="truncate">{cat.name}</span>
                      </span>
                      {isSelected && (
                        <CheckIcon className="size-3 shrink-0" aria-hidden="true" />
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </fieldset>

          {/* 2. Independent Notification Urgency */}
          <fieldset className="space-y-1.5">
            <legend className="flex items-center justify-between text-xs font-medium text-foreground">
              <span>通知实时性（独立控制）</span>
              {selectedCategory && urgency === null && (
                <Badge
                  variant="outline"
                  className={cn(
                    "h-4 rounded-sm px-1 text-[10px] font-normal",
                    getUrgencyMeta(selectedCategory.defaultUrgency).badgeClass,
                  )}
                >
                  默认 {getUrgencyMeta(selectedCategory.defaultUrgency).shortLabel}
                </Badge>
              )}
            </legend>
            <div
              role="radiogroup"
              aria-label="选择通知实时性"
              onKeyDown={(event) =>
                handleRadioGroupKeyDown(
                  event,
                  urgencyValues,
                  selectedUrgencyIdx,
                  setUrgency,
                )
              }
              className="grid grid-cols-2 gap-1.5"
            >
              {URGENCY_CHOICES.map((choice, index) => {
                const Icon = choice.icon;
                const isSelected = urgency === choice.value;
                return (
                  <button
                    key={choice.value ?? "default"}
                    type="button"
                    role="radio"
                    aria-checked={isSelected}
                    tabIndex={index === focusableUrgencyIdx ? 0 : -1}
                    onClick={() => setUrgency(choice.value)}
                    className={cn(
                      "flex flex-col items-start gap-0.5 rounded-lg border px-2.5 py-1.5 text-left transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                      isSelected
                        ? "border-foreground bg-muted/70 text-foreground"
                        : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                    )}
                  >
                    <span className="flex items-center gap-1.5 text-xs font-medium">
                      <Icon className="size-3 shrink-0" aria-hidden="true" />
                      <span>{choice.label}</span>
                    </span>
                    <span className="text-[10px] leading-tight text-muted-foreground">
                      {choice.subLabel}
                    </span>
                  </button>
                );
              })}
            </div>
          </fieldset>

          {/* 3. Scope */}
          <fieldset className="space-y-1.5">
            <legend className="text-xs font-medium text-foreground">
              生效范围
            </legend>
            <div
              role="radiogroup"
              aria-label="选择生效范围"
              onKeyDown={(event) =>
                handleRadioGroupKeyDown(
                  event,
                  scopeValues,
                  selectedScopeIdx,
                  setScope,
                )
              }
              className="space-y-1.5"
            >
              {TRIAGE_SCOPE_OPTIONS.map((option, index) => {
                const isSelected = scope === option.value;
                return (
                  <button
                    key={option.value}
                    type="button"
                    role="radio"
                    aria-checked={isSelected}
                    tabIndex={index === focusableScopeIdx ? 0 : -1}
                    onClick={() => setScope(option.value)}
                    className={cn(
                      "flex w-full items-start gap-2 rounded-lg border px-2.5 py-2 text-left transition-colors focus-visible:border-ring focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none",
                      isSelected
                        ? "border-foreground bg-muted/70 text-foreground"
                        : "border-border bg-background text-muted-foreground hover:bg-muted/35 hover:text-foreground",
                    )}
                  >
                    <span
                      aria-hidden="true"
                      className={cn(
                        "mt-0.5 flex size-3.5 shrink-0 items-center justify-center rounded-full border",
                        isSelected
                          ? "border-foreground bg-foreground text-background"
                          : "border-muted-foreground/50",
                      )}
                    >
                      {isSelected && <span className="size-1.5 rounded-full bg-current" />}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block text-xs font-medium text-foreground">
                        {option.label}
                      </span>
                      <span className="block text-[11px] leading-snug text-muted-foreground">
                        {option.description}
                      </span>
                    </span>
                  </button>
                );
              })}
            </div>
          </fieldset>

          {/* Optional semantic memory note */}
          {scope === "semanticMemory" && (
            <div className="space-y-1.5">
              <label
                htmlFor={noteFieldId}
                className="block text-xs font-medium text-foreground"
              >
                语义纠错备注（可选）
              </label>
              <Textarea
                ref={noteTextareaRef}
                id={noteFieldId}
                value={userNote}
                onChange={(event) => setUserNote(event.currentTarget.value)}
                rows={2}
                placeholder="例如：账单发票通知归入财务，发货提醒归入物流"
                className="min-h-14 resize-none text-xs"
              />
            </div>
          )}

          <div className="flex items-center justify-end gap-2 border-t border-border pt-3">
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={markTriageMutation.isPending}
              onClick={() => handleOpenChange(false)}
              className="h-7.5 px-2.5 text-xs"
            >
              取消
            </Button>
            <Button
              type="submit"
              size="sm"
              disabled={markTriageMutation.isPending || categories.length === 0}
              className="h-7.5 gap-1.5 px-3 text-xs"
            >
              {markTriageMutation.isPending ? (
                <>
                  <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                  应用中...
                </>
              ) : (
                "确认调整"
              )}
            </Button>
          </div>
        </form>
      </PopoverContent>
    </Popover>
  );
}
