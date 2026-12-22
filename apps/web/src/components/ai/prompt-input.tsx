import * as React from "react";
import { ArrowUpIcon, PlusIcon, SquareIcon } from "@animateicons/react/lucide";
import { InputGroup, InputGroupAddon, InputGroupTextarea } from "@/components/ui/input-group";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { cn, isString } from "@/lib/utils";
import {
  Attachment,
  AttachmentInfo,
  AttachmentPreview,
  AttachmentRemove,
  Attachments,
  type PromptAttachmentItem,
} from "./attachment";

const MAX_ATTACHMENTS_PER_TURN = 10;

export type PromptEffortLevel = "low" | "medium" | "high";

interface PromptModelOption {
  id: string;
  label: string;
}

const DEFAULT_EFFORT_OPTIONS: readonly { value: PromptEffortLevel; label: string }[] = [
  { value: "low", label: "Effort Low" },
  { value: "medium", label: "Effort Medium" },
  { value: "high", label: "Effort High" },
];

export interface PromptInputProps {
  value: string;
  onChange: (value: string) => void;
  onSubmit: () => void;
  onCancel?: () => void;
  isRunning?: boolean;
  disabled?: boolean;
  placeholder?: string;
  attachments: readonly PromptAttachmentItem[];
  onAddFiles: (files: File[]) => void;
  onRemoveAttachment: (id: string) => void;
  /** Toggle pill-shaped Model & Effort selectors with a single flag. */
  showModelControls?: boolean;
  models?: readonly PromptModelOption[];
  selectedModel?: string;
  onSelectModel?: (modelId: string) => void;
  selectedEffort?: PromptEffortLevel;
  onSelectEffort?: (effort: PromptEffortLevel) => void;
  textareaRef?: React.RefObject<HTMLTextAreaElement | null>;
}

function toEffortLevel(raw: string | null): PromptEffortLevel | null {
  switch (raw) {
    case "low":
    case "medium":
    case "high":
      return raw;
    default:
      return null;
  }
}

export function PromptInput({
  value,
  onChange,
  onSubmit,
  onCancel,
  isRunning = false,
  disabled = false,
  placeholder = "询问小助手或下达邮件整理指令…",
  attachments,
  onAddFiles,
  onRemoveAttachment,
  showModelControls = false,
  models = [],
  selectedModel,
  onSelectModel,
  selectedEffort = "medium",
  onSelectEffort,
  textareaRef,
}: PromptInputProps) {
  const fileInputRef = React.useRef<HTMLInputElement | null>(null);
  const [isDragOver, setIsDragOver] = React.useState(false);

  const plusIcon = useAnimatedIcon({ initial: false, hover: true });
  const sendIcon = useAnimatedIcon({ initial: false, hover: true });
  const stopIcon = useAnimatedIcon({ initial: false, hover: true });

  const canSubmit = !disabled && (value.trim().length > 0 || attachments.length > 0);
  const remainingSlots = Math.max(0, MAX_ATTACHMENTS_PER_TURN - attachments.length);

  const enqueueFiles = (incoming: FileList | File[] | null) => {
    if (!incoming || remainingSlots <= 0) {
      return;
    }

    const list = Array.from(incoming).slice(0, remainingSlots);

    if (list.length > 0) {
      onAddFiles(list);
    }
  };

  const activeModelOption = models.find((m) => m.id === selectedModel) ?? models[0];

  return (
    <InputGroup
      data-slot="prompt-input"
      onDragOver={(e) => {
        e.preventDefault();

        if (!isDragOver) {
          setIsDragOver(true);
        }
      }}
      onDragLeave={() => setIsDragOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setIsDragOver(false);
        enqueueFiles(e.dataTransfer.files);
      }}
      className={cn(
        "h-auto flex-col items-stretch rounded-2xl border border-border/70 bg-muted/50 transition-colors focus-within:border-ring focus-within:bg-background",
        isDragOver && "border-primary bg-primary/5 ring-2 ring-primary/25",
      )}
    >
      <input
        ref={fileInputRef}
        type="file"
        multiple
        className="hidden"
        aria-label="选择附件文件"
        data-testid="prompt-file-input"
        onChange={(e) => {
          enqueueFiles(e.target.files);
          e.target.value = "";
        }}
      />

      {attachments.length > 0 && (
        <InputGroupAddon align="block-start" className="px-2.5 pt-2 pb-0">
          <Attachments>
            {attachments.map((item) => (
              <Attachment key={item.id}>
                <AttachmentPreview item={item} />
                <AttachmentInfo item={item} />
                <AttachmentRemove onRemove={() => onRemoveAttachment(item.id)} />
              </Attachment>
            ))}
          </Attachments>
        </InputGroupAddon>
      )}

      <InputGroupTextarea
        ref={textareaRef}
        value={value}
        disabled={disabled}
        rows={2}
        placeholder={placeholder}
        onChange={(e) => onChange(e.target.value)}
        onPaste={(e) => {
          if (e.clipboardData.files.length > 0) {
            enqueueFiles(e.clipboardData.files);
          }
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();

            if (canSubmit && !isRunning) {
              onSubmit();
            }
          }
        }}
        className="min-h-11 max-h-32 px-3 pt-2.5 pb-1 text-xs leading-relaxed"
      />

      <InputGroupAddon
        align="block-end"
        className="w-full justify-between gap-1.5 px-2.5 pt-1 pb-2"
      >
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type="button"
                disabled={disabled || remainingSlots <= 0}
                onClick={() => fileInputRef.current?.click()}
                aria-label="添加附件"
                data-testid="prompt-attach-btn"
                className="inline-flex size-7 shrink-0 items-center justify-center rounded-full border border-border/70 bg-background text-muted-foreground transition-colors hover:bg-accent hover:text-foreground disabled:opacity-50"
                {...plusIcon.triggerProps}
              />
            }
          >
            <PlusIcon size={14} className="size-3.5" {...plusIcon.iconProps} />
          </TooltipTrigger>
          <TooltipContent side="top">添加附件</TooltipContent>
        </Tooltip>

        <div className="flex min-w-0 items-center gap-1.5">
          {showModelControls && (
            <>
              {models.length > 0 && (
                <Select
                  value={activeModelOption?.id ?? ""}
                  onValueChange={(next) => {
                    if (isString(next) && next.length > 0) {
                      onSelectModel?.(next);
                    }
                  }}
                >
                  <SelectTrigger
                    size="sm"
                    data-testid="prompt-model-select"
                    className="h-7 max-w-28 rounded-full border-border/70 bg-background px-2.5 text-[11px]"
                  >
                    <SelectValue placeholder="Model">
                      {activeModelOption?.label ?? "Model"}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {models.map((model) => (
                      <SelectItem key={model.id} value={model.id} className="text-xs">
                        {model.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              )}

              <Select
                value={selectedEffort}
                onValueChange={(next) => {
                  const parsed = isString(next) ? toEffortLevel(next) : null;

                  if (parsed) {
                    onSelectEffort?.(parsed);
                  }
                }}
              >
                <SelectTrigger
                  size="sm"
                  data-testid="prompt-effort-select"
                  className="h-7 rounded-full border-border/70 bg-background px-2.5 text-[11px]"
                >
                  <SelectValue>
                    {DEFAULT_EFFORT_OPTIONS.find((opt) => opt.value === selectedEffort)?.label ??
                      "Effort Medium"}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {DEFAULT_EFFORT_OPTIONS.map((opt) => (
                    <SelectItem key={opt.value} value={opt.value} className="text-xs">
                      {opt.label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </>
          )}

          {isRunning ? (
            <Tooltip>
              <TooltipTrigger
                render={
                  <button
                    type="button"
                    onClick={onCancel}
                    aria-label="停止生成"
                    className="inline-flex size-7 shrink-0 items-center justify-center rounded-full bg-destructive text-destructive-foreground transition-opacity hover:opacity-90"
                    {...stopIcon.triggerProps}
                  />
                }
              >
                <SquareIcon size={12} className="size-3" {...stopIcon.iconProps} />
              </TooltipTrigger>
              <TooltipContent side="top">停止生成</TooltipContent>
            </Tooltip>
          ) : (
            <Tooltip>
              <TooltipTrigger
                render={
                  <button
                    type="button"
                    disabled={!canSubmit}
                    onClick={onSubmit}
                    aria-label="发送消息"
                    data-testid="prompt-submit-btn"
                    className={cn(
                      "inline-flex size-7 shrink-0 items-center justify-center rounded-full transition-colors",
                      canSubmit
                        ? "bg-foreground text-background hover:bg-foreground/90"
                        : "bg-muted-foreground/25 text-muted-foreground",
                    )}
                    {...sendIcon.triggerProps}
                  />
                }
              >
                <ArrowUpIcon size={14} className="size-3.5" {...sendIcon.iconProps} />
              </TooltipTrigger>
              <TooltipContent side="top">发送 (Enter)</TooltipContent>
            </Tooltip>
          )}
        </div>
      </InputGroupAddon>
    </InputGroup>
  );
}
