import {
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactElement,
} from "react";
import { useTranslation } from "react-i18next";
import { SparklesIcon, XIcon } from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  BellIcon,
  BellOffIcon,
  BellRingIcon,
  CheckIcon,
  Loader2Icon,
  TagIcon,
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
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  getCategoryDotClass,
  getUrgencyMeta,
  isUrgencyLevel,
} from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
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
  tooltip?: string;
  tooltipSide?: "top" | "bottom" | "left" | "right";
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

const URGENCY_CHOICE_VALUES: ReadonlyArray<UrgencyLevel | null> = [
  "instant",
  "digest",
  "silent",
  null,
];

const TRIAGE_SCOPE_VALUES: ReadonlyArray<TriageMarkScope> = [
  "singleMessage",
  "senderRule",
  "domainRule",
  "semanticMemory",
];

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
  tooltip,
  tooltipSide = "bottom",
  align = "end",
  side = "bottom",
}: MarkTriagePopoverProps) {
  const { t } = useTranslation("triage");
  const baseId = useId();
  const markTriageMutation = useMarkMessageTriage();
  const deleteRuleMutation = useDeleteRule();

  const urgencyChoices: ReadonlyArray<{
    value: UrgencyLevel | null;
    label: string;
    subLabel: string;
    icon: typeof BellRingIcon;
  }> = [
    {
      value: "instant",
      label: t("urgency.choices.instantLabel"),
      subLabel: t("urgency.choices.instantSub"),
      icon: BellRingIcon,
    },
    {
      value: "digest",
      label: t("urgency.choices.digestLabel"),
      subLabel: t("urgency.choices.digestSub"),
      icon: BellIcon,
    },
    {
      value: "silent",
      label: t("urgency.choices.silentLabel"),
      subLabel: t("urgency.choices.silentSub"),
      icon: BellOffIcon,
    },
    {
      value: null,
      label: t("urgency.followCategoryDefault"),
      subLabel: t("urgency.followCategoryDefaultSub"),
      icon: TagIcon,
    },
  ];

  const scopeOptions: ReadonlyArray<{
    value: TriageMarkScope;
    label: string;
    description: string;
  }> = [
    {
      value: "singleMessage",
      label: t("scope.options.singleMessage.label"),
      description: t("scope.options.singleMessage.description"),
    },
    {
      value: "senderRule",
      label: t("scope.options.senderRule.label"),
      description: t("scope.options.senderRule.description"),
    },
    {
      value: "domainRule",
      label: t("scope.options.domainRule.label"),
      description: t("scope.options.domainRule.description"),
    },
    {
      value: "semanticMemory",
      label: t("scope.options.semanticMemory.label"),
      description: t("scope.options.semanticMemory.description"),
    },
  ];

  const getUrgencySubText = (level: string) => {
    switch (level) {
      case "instant":
        return t("urgency.choices.instantZh");
      case "digest":
        return t("urgency.choices.digestZh");
      case "silent":
        return t("urgency.choices.silentZh");
      default:
        return t("urgency.choices.fallbackZh");
    }
  };

  const formatUrgencyDisplay = (
    urgencyValue: UrgencyLevel | null,
    categoryDefault?: UrgencyLevel,
  ): string => {
    if (urgencyValue === null) {
      if (categoryDefault) {
        const meta = getUrgencyMeta(categoryDefault);
        return t("urgency.followCategoryDefaultWithLabel", {
          label: meta.shortLabel,
        });
      }
      return t("urgency.followCategoryDefault");
    }
    const meta = getUrgencyMeta(urgencyValue);
    return t("urgency.display", {
      shortLabel: meta.shortLabel,
      zhLabel: getUrgencySubText(urgencyValue),
    });
  };

  const initialUrgency = isUrgencyLevel(message.urgency) ? message.urgency : null;

  const [open, setOpen] = useState(false);
  const [tooltipOpen, setTooltipOpen] = useState(false);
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
  const closeIcon = useAnimatedIcon({ initial: false, hover: true });
  const semanticIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !switchingToSemantic,
  });

  const noteTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const popoverContentRef = useRef<HTMLDivElement | null>(null);
  const activeMessageIdRef = useRef(message.id);
  const submitSeqRef = useRef(0);
  const sessionBaselineRef = useRef<TriageBaseline>({
    categoryId: message.categoryId,
    urgency: initialUrgency,
  });

  if (trackedMessageId !== message.id) {
    setTrackedMessageId(message.id);
    setOpen(false);
    setTooltipOpen(false);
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
      setTooltipOpen(false);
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
          t("undoRuleDeleteFallback"),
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
      const targetCatName = getLocalizedCategoryName(
        result.categoryId,
        targetCat?.name,
      );
      const urgencyText = formatUrgencyDisplay(
        result.urgency,
        targetCat?.defaultUrgency,
      );
      const scopeLabel =
        scopeOptions.find((item) => item.value === result.scope)?.label ??
        result.scope;

      const createdArtifactId = result.createdRuleId ?? result.createdMemoryId;
      let undone = false;
      const toastId = toast.add({
        type: "success",
        title: t("toast.updatedTitle", { category: targetCatName }),
        description: t("toast.updatedDescription", {
          urgency: urgencyText,
          scope: scopeLabel,
        }),
        timeout: 8000,
        actionProps: {
          children: t("toast.undo"),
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
                  title: t("toast.undoneTitle"),
                  description: result.createdRuleId
                    ? t("toast.undoneRule")
                    : result.createdMemoryId
                      ? t("toast.undoneMemory")
                      : t("toast.undoneMessage"),
                });
              } catch (undoError) {
                toast.add({
                  type: "error",
                  title: t("toast.undoErrorTitle"),
                  description: sanitizeCredentialError(
                    undoError,
                    undefined,
                    t("toast.undoErrorFallback"),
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
        sanitizeCredentialError(error, undefined, t("submitErrorFallback")),
      );
    }
  };

  const noteFieldId = `${baseId}-user-note`;

  const categoryValues = categories.map((cat) => cat.id);
  const selectedCategoryIdx = categoryValues.indexOf(categoryId);
  const focusableCategoryIdx = selectedCategoryIdx >= 0 ? selectedCategoryIdx : 0;

  const urgencyValues = URGENCY_CHOICE_VALUES;
  const selectedUrgencyIdx = urgencyValues.indexOf(urgency);
  const focusableUrgencyIdx = selectedUrgencyIdx >= 0 ? selectedUrgencyIdx : 0;

  const scopeValues = TRIAGE_SCOPE_VALUES;
  const selectedScopeIdx = scopeValues.indexOf(scope);
  const focusableScopeIdx = selectedScopeIdx >= 0 ? selectedScopeIdx : 0;

  return (
    <Popover open={open} onOpenChange={handleOpenChange}>
      {tooltip ? (
        <Tooltip
          open={open ? false : tooltipOpen}
          onOpenChange={(nextTooltipOpen) => {
            setTooltipOpen(open ? false : nextTooltipOpen);
          }}
        >
          <PopoverTrigger render={<TooltipTrigger render={trigger} />} />
          <TooltipContent side={tooltipSide}>{tooltip}</TooltipContent>
        </Tooltip>
      ) : (
        <PopoverTrigger render={trigger} />
      )}
      <PopoverContent
        ref={popoverContentRef}
        initialFocus={popoverContentRef}
        align={align}
        side={side}
        onClick={(event) => event.stopPropagation()}
        onKeyDown={(event) => event.stopPropagation()}
        className="max-h-[min(82svh,36rem)] w-[min(23.5rem,calc(100vw-1.5rem))] overflow-y-auto p-4"
      >
        <PopoverHeader className="pr-6">
          <div className="flex items-center gap-1.5">
            <TagIcon className="size-3.5 text-foreground" aria-hidden="true" />
            <PopoverTitle>{t("title")}</PopoverTitle>
          </div>
          <PopoverDescription className="truncate">
            {message.fromName?.trim()
              ? `${message.fromName.trim()} <${message.fromEmail}>`
              : message.fromEmail}
          </PopoverDescription>
        </PopoverHeader>

        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label={t("closeAria")}
                onClick={() => handleOpenChange(false)}
                className="absolute top-3 right-3 text-muted-foreground hover:text-foreground"
                {...closeIcon.triggerProps}
              />
            }
          >
            <XIcon size={14} className="size-3.5" {...closeIcon.iconProps} />
          </TooltipTrigger>
          <TooltipContent side="left">{t("closeAria")}</TooltipContent>
        </Tooltip>

        {warningState && (
          <Alert
            role="alert"
            className="border-amber-500/40 bg-amber-500/10 text-amber-950 dark:border-amber-400/35 dark:bg-amber-400/10 dark:text-amber-100"
          >
            <AlertTriangleIcon className="size-4 text-amber-600 dark:text-amber-300" />
            <AlertTitle className="text-xs font-semibold">
              {t("warning.title")}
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
                  {...semanticIcon.triggerProps}
                >
                  {switchingToSemantic ? (
                    <Loader2Icon className="size-3 animate-spin" aria-hidden="true" />
                  ) : (
                    <SparklesIcon size={12} className="size-3" {...semanticIcon.iconProps} />
                  )}
                  {t("warning.switchToSemantic")}
                </Button>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  disabled={switchingToSemantic}
                  onClick={() => handleOpenChange(false)}
                  className="h-7 bg-background/80 px-2 text-[11px]"
                >
                  {t("warning.keepAndClose")}
                </Button>
              </div>
            </AlertDescription>
          </Alert>
        )}

        {submitError && (
          <Alert variant="destructive" className="py-2.5">
            <AlertTitle className="text-xs">{t("submitErrorTitle")}</AlertTitle>
            <AlertDescription className="text-xs">{submitError}</AlertDescription>
          </Alert>
        )}

        <form onSubmit={handleSubmit} className="space-y-3.5">
          {/* 1. Target Category */}
          <fieldset className="space-y-1.5">
            <legend className="text-xs font-medium text-foreground">
              {t("category.legend")}
            </legend>
            {categories.length === 0 ? (
              <p className="rounded-md border border-dashed border-border px-2.5 py-2 text-xs text-muted-foreground">
                {t("category.empty")}
              </p>
            ) : (
              <div
                role="radiogroup"
                aria-label={t("category.ariaLabel")}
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
                        <span className="truncate">
                          {getLocalizedCategoryName(cat.id, cat.name)}
                        </span>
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
              <span>{t("urgency.legend")}</span>
              {selectedCategory && urgency === null && (
                <Badge
                  variant="outline"
                  className={cn(
                    "h-4 rounded-sm px-1 text-[10px] font-normal",
                    getUrgencyMeta(selectedCategory.defaultUrgency).badgeClass,
                  )}
                >
                  {t("urgency.defaultBadge", {
                    label: getUrgencyMeta(selectedCategory.defaultUrgency).shortLabel,
                  })}
                </Badge>
              )}
            </legend>
            <div
              role="radiogroup"
              aria-label={t("urgency.ariaLabel")}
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
              {urgencyChoices.map((choice, index) => {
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
              {t("scope.legend")}
            </legend>
            <div
              role="radiogroup"
              aria-label={t("scope.ariaLabel")}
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
              {scopeOptions.map((option, index) => {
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
                {t("note.label")}
              </label>
              <Textarea
                ref={noteTextareaRef}
                id={noteFieldId}
                value={userNote}
                onChange={(event) => setUserNote(event.currentTarget.value)}
                rows={2}
                placeholder={t("note.placeholder")}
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
              {t("actions.cancel")}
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
                  {t("actions.submitting")}
                </>
              ) : (
                t("actions.submit")
              )}
            </Button>
          </div>
        </form>
      </PopoverContent>
    </Popover>
  );
}
