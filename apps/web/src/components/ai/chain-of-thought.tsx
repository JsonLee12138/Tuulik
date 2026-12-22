import * as React from "react";
import { BrainIcon, ChevronDownIcon } from "@animateicons/react/lucide";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { cn } from "@/lib/utils";
import { TraceLine, TraceTitle } from "./trace";

export interface ChainOfThoughtProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  className?: string;
  children: React.ReactNode;
}

export function ChainOfThought({ open, onOpenChange, className, children }: ChainOfThoughtProps) {
  return (
    <Collapsible
      open={open}
      onOpenChange={onOpenChange}
      data-slot="chain-of-thought"
      className={cn(
        "flex w-full min-w-0 flex-col rounded-xl border border-border/60 bg-muted/25 px-2.5 py-2",
        className,
      )}
    >
      {children}
    </Collapsible>
  );
}

export interface ChainOfThoughtHeaderProps {
  label: string;
  running?: boolean;
  className?: string;
}

export const ChainOfThoughtHeader = React.memo(function ChainOfThoughtHeader({
  label,
  running = false,
  className,
}: ChainOfThoughtHeaderProps) {
  const brainIcon = useAnimatedIcon({ initial: false, hover: true, animating: running });

  return (
    <CollapsibleTrigger
      data-slot="chain-of-thought-trigger"
      className={cn(
        "group/cot-trigger flex w-full cursor-pointer items-center justify-between gap-2 text-left text-xs text-muted-foreground outline-none transition-colors hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/40",
        className,
      )}
      {...brainIcon.triggerProps}
    >
      <TraceLine status={running ? "running" : undefined} className="text-xs">
        <BrainIcon size={14} className="size-3.5 shrink-0" {...brainIcon.iconProps} />
        <TraceTitle>{label}</TraceTitle>
      </TraceLine>
      <ChevronDownIcon
        size={13}
        aria-hidden="true"
        className="size-3.5 shrink-0 text-muted-foreground transition-transform duration-200 group-aria-expanded/cot-trigger:rotate-180"
      />
    </CollapsibleTrigger>
  );
});

export interface ChainOfThoughtContentProps {
  className?: string;
  children: React.ReactNode;
}

export function ChainOfThoughtContent({ className, children }: ChainOfThoughtContentProps) {
  return (
    <CollapsibleContent
      data-slot="chain-of-thought-content"
      className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-200 data-ending-style:h-0 data-starting-style:h-0"
    >
      <div className={cn("mt-2 flex flex-col gap-2 pt-0.5", className)}>{children}</div>
    </CollapsibleContent>
  );
}

type ChainOfThoughtStepStatus = "complete" | "active" | "pending" | "error";

export interface ChainOfThoughtStepProps {
  icon: React.ReactNode;
  label: string;
  description?: string;
  status?: ChainOfThoughtStepStatus;
  isLast?: boolean;
  children?: React.ReactNode;
}

export const ChainOfThoughtStep = React.memo(function ChainOfThoughtStep({
  icon,
  label,
  description,
  status = "complete",
  isLast = false,
  children,
}: ChainOfThoughtStepProps) {
  const traceStatus =
    status === "active"
      ? "running"
      : status === "error"
        ? "error"
        : status === "pending"
          ? "pending"
          : undefined;

  return (
    <div
      data-slot="chain-of-thought-step"
      data-status={status}
      className="flex min-w-0 gap-2 text-xs"
    >
      <div className="flex shrink-0 flex-col items-center">
        <span
          aria-hidden="true"
          className={cn(
            "flex size-5 items-center justify-center rounded-full border border-border/70 bg-background text-muted-foreground",
            status === "active" && "border-primary/40 text-primary",
            status === "error" && "border-destructive/40 text-destructive",
          )}
        >
          {icon}
        </span>
        {!isLast && <span aria-hidden="true" className="mt-1 w-px flex-1 bg-border/70" />}
      </div>
      <div className={cn("min-w-0 flex-1 space-y-1", !isLast && "pb-1.5")}>
        <div className="flex min-w-0 items-center justify-between gap-2 pt-0.5">
          <TraceLine status={traceStatus} className="text-xs">
            <TraceTitle>{label}</TraceTitle>
          </TraceLine>
          {description && (
            <span className="shrink-0 truncate text-[10px] text-muted-foreground/80">
              {description}
            </span>
          )}
        </div>
        {children}
      </div>
    </div>
  );
});
