import * as React from "react";
import { FileTextIcon, ImageIcon, XIcon } from "@animateicons/react/lucide";
import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { formatBytes } from "@/lib/format";
import { cn } from "@/lib/utils";

export interface PromptAttachmentItem {
  id: string;
  file: File;
  name: string;
  size: number;
  mimeType: string;
  previewUrl?: string;
}

export function Attachments({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="attachments"
      className={cn("flex w-full flex-wrap items-center gap-1.5", className)}
      {...props}
    />
  );
}

export function Attachment({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="attachment"
      className={cn(
        "inline-flex max-w-full items-center gap-1.5 rounded-lg border border-border/80 bg-background px-1.5 py-1 text-xs shadow-xs",
        className,
      )}
      {...props}
    />
  );
}

export function AttachmentPreview({ item }: { item: PromptAttachmentItem }) {
  const imageIcon = useAnimatedIcon({ initial: false, hover: true });
  const fileIcon = useAnimatedIcon({ initial: false, hover: true });
  const [previewOpen, setPreviewOpen] = React.useState(false);
  const isImage = item.mimeType.startsWith("image/");

  if (isImage && item.previewUrl) {
    return (
      <>
        <Tooltip>
          <TooltipTrigger
            render={
              <button
                type="button"
                onClick={() => setPreviewOpen(true)}
                aria-label={`预览图片 ${item.name}`}
                data-testid={`attachment-preview-trigger-${item.id}`}
                className="group relative size-6 shrink-0 cursor-zoom-in overflow-hidden rounded ring-1 ring-border/70 transition-all hover:ring-primary/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              />
            }
          >
            <img src={item.previewUrl} alt={item.name} className="size-full object-cover" />
          </TooltipTrigger>
          <TooltipContent side="top">点击预览图片</TooltipContent>
        </Tooltip>
        <Dialog open={previewOpen} onOpenChange={setPreviewOpen}>
          <DialogContent className="sm:max-w-2xl" data-testid="attachment-image-preview-dialog">
            <DialogHeader>
              <DialogTitle className="truncate text-sm">{item.name}</DialogTitle>
              <DialogDescription className="text-xs">
                {formatBytes(item.size)} · {item.mimeType}
              </DialogDescription>
            </DialogHeader>
            <DialogBody className="flex items-center justify-center py-2">
              <img
                src={item.previewUrl}
                alt={item.name}
                className="max-h-[70vh] w-auto max-w-full rounded-md object-contain"
              />
            </DialogBody>
          </DialogContent>
        </Dialog>
      </>
    );
  }

  return (
    <span
      className="flex size-6 shrink-0 items-center justify-center rounded bg-muted text-muted-foreground"
      {...(isImage ? imageIcon.triggerProps : fileIcon.triggerProps)}
    >
      {isImage ? (
        <ImageIcon size={13} className="size-3.5" {...imageIcon.iconProps} />
      ) : (
        <FileTextIcon size={13} className="size-3.5" {...fileIcon.iconProps} />
      )}
    </span>
  );
}

export function AttachmentInfo({ item }: { item: PromptAttachmentItem }) {
  return (
    <div className="flex min-w-0 max-w-36 flex-col">
      <Tooltip>
        <TooltipTrigger
          render={<span className="truncate text-[11px] font-medium text-foreground" />}
        >
          {item.name}
        </TooltipTrigger>
        <TooltipContent side="top">{item.name}</TooltipContent>
      </Tooltip>
      <span className="truncate text-[10px] tabular-nums text-muted-foreground">
        {formatBytes(item.size)}
      </span>
    </div>
  );
}

export function AttachmentRemove({ onRemove }: { onRemove: () => void }) {
  const closeIcon = useAnimatedIcon({ initial: false, hover: true });

  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            type="button"
            onClick={onRemove}
            aria-label="移除附件"
            className="inline-flex size-4 shrink-0 items-center justify-center rounded-sm text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
            {...closeIcon.triggerProps}
          />
        }
      >
        <XIcon size={11} className="size-3" {...closeIcon.iconProps} />
      </TooltipTrigger>
      <TooltipContent side="top">移除附件</TooltipContent>
    </Tooltip>
  );
}
