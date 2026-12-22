import * as React from "react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export function Suggestions({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="suggestions"
      className={cn(
        "flex items-center gap-1.5 overflow-x-auto pb-0.5 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden",
        className,
      )}
      {...props}
    />
  );
}

export interface SuggestionProps extends Omit<
  React.ComponentProps<typeof Button>,
  "onClick" | "children" | "onSelect"
> {
  suggestion: string;
  onSelect: (suggestion: string) => void;
}

export function Suggestion({
  suggestion,
  onSelect,
  className,
  disabled,
  ...props
}: SuggestionProps) {
  return (
    <Button
      type="button"
      variant="outline"
      size="xs"
      disabled={disabled}
      onClick={() => onSelect(suggestion)}
      className={cn(
        "h-7 shrink-0 rounded-full border-border/80 bg-background px-2.5 text-[11px] font-normal text-foreground hover:border-primary/40 hover:bg-accent",
        className,
      )}
      {...props}
    >
      {suggestion}
    </Button>
  );
}
