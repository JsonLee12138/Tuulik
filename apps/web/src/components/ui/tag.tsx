"use client";

import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { XIcon } from "lucide-react";
import { cn, isNumber, isString } from "@/lib/utils";

const tagVariants = cva(
  "group/tag relative inline-flex w-fit shrink-0 items-center justify-center gap-1 overflow-hidden font-medium whitespace-nowrap transition-colors has-disabled:pointer-events-none has-disabled:cursor-not-allowed has-disabled:opacity-50 aria-disabled:pointer-events-none aria-disabled:cursor-not-allowed aria-disabled:opacity-50 data-[disabled=true]:pointer-events-none data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50",
  {
    variants: {
      variant: {
        default: "bg-muted text-foreground",
        secondary: "bg-secondary text-secondary-foreground",
        outline: "border border-border bg-background text-foreground",
        primary: "bg-primary text-primary-foreground",
        destructive: "bg-destructive/10 text-destructive dark:bg-destructive/20",
      },
      size: {
        sm: "h-[calc(--spacing(5.25))] rounded-sm px-1.5 text-xs",
        default: "h-6 rounded-md px-2 text-xs",
        lg: "h-7 rounded-md px-2.5 text-sm",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "sm",
    },
  },
);

const tagRemoveVariants = cva(
  "pointer-events-none invisible absolute inset-y-0 right-0 inline-flex items-center justify-end rounded-r-sm bg-linear-to-l pr-1 pl-3 opacity-0 transition-[opacity,visibility,color] duration-150 focus-visible:ring-1 focus-visible:ring-ring focus-visible:outline-none focus-visible:ring-inset group-hover/tag:pointer-events-auto group-hover/tag:visible group-hover/tag:opacity-100 group-focus-within/tag:pointer-events-auto group-focus-within/tag:visible group-focus-within/tag:opacity-100 group-data-[hovered=true]/tag:pointer-events-auto group-data-[hovered=true]/tag:visible group-data-[hovered=true]/tag:opacity-100 [@media(hover:none)]:pointer-events-auto [@media(hover:none)]:visible [@media(hover:none)]:opacity-100 group-aria-disabled/tag:hidden! group-aria-readonly/tag:hidden! group-data-[disabled=true]/tag:hidden! group-data-[readonly=true]/tag:hidden! aria-disabled:hidden!",
  {
    variants: {
      variant: {
        default:
          "from-muted from-65% via-muted/90 via-80% to-transparent text-muted-foreground/75 hover:text-foreground active:text-foreground/65 focus-visible:text-foreground",
        secondary:
          "from-secondary from-65% via-secondary/90 via-80% to-transparent text-secondary-foreground/70 hover:text-secondary-foreground active:text-secondary-foreground/60 focus-visible:text-secondary-foreground",
        outline:
          "from-background from-65% via-background/90 via-80% to-transparent text-muted-foreground/75 hover:text-foreground active:text-foreground/65 focus-visible:text-foreground",
        primary:
          "from-primary from-65% via-primary/90 via-80% to-transparent text-primary-foreground/80 hover:text-primary-foreground active:text-primary-foreground/70 focus-visible:text-primary-foreground",
        destructive:
          "from-background from-65% via-background/90 via-80% to-transparent text-destructive/80 hover:text-destructive active:text-destructive/70 focus-visible:text-destructive",
      },
    },
    defaultVariants: {
      variant: "default",
    },
  },
);

export interface TagProps extends React.ComponentProps<"span">, VariantProps<typeof tagVariants> {
  /** Enables the remove button (defaults to `true` when `onRemove` is provided). */
  removable?: boolean;
  /** Controls whether the remove button reveals on hover/focus (`"hover"`) or stays visible (`"always"`). */
  removeMode?: "hover" | "always";
  /** Click callback fired when the user clicks the remove button. */
  onRemove?: (event: React.MouseEvent<HTMLButtonElement>) => void;
  /** Custom accessible label for the remove button. */
  removeLabel?: string;
  /** Disables tag interaction and hides the remove button. */
  disabled?: boolean;
  /** Marks the tag read-only and hides the remove button. */
  readOnly?: boolean;
}

/**
 * Compact pill/tag component with optional hover-overlay or always-visible remove action.
 */
function Tag({
  className,
  variant = "default",
  size = "sm",
  removable,
  removeMode = "hover",
  onRemove,
  removeLabel,
  disabled = false,
  readOnly = false,
  children,
  onPointerEnter,
  onPointerLeave,
  ...props
}: TagProps) {
  const [isHovered, setIsHovered] = React.useState(false);
  const canRemove = Boolean((removable ?? Boolean(onRemove)) && !disabled && !readOnly);

  const resolvedRemoveLabel =
    removeLabel ??
    (isString(children) || isNumber(children) ? `Remove ${children}` : "Remove item");

  return (
    <span
      data-slot="tag"
      data-hovered={isHovered ? "true" : undefined}
      data-disabled={disabled ? "true" : undefined}
      data-readonly={readOnly ? "true" : undefined}
      aria-disabled={disabled || undefined}
      onPointerEnter={(event) => {
        onPointerEnter?.(event);

        if (event.pointerType !== "touch") {
          setIsHovered(true);
        }
      }}
      onPointerLeave={(event) => {
        onPointerLeave?.(event);
        setIsHovered(false);
      }}
      className={cn(tagVariants({ variant, size }), className)}
      {...props}
    >
      {children}
      {canRemove && (
        <button
          type="button"
          data-slot="tag-remove"
          aria-label={resolvedRemoveLabel}
          onPointerDown={(event) => {
            event.stopPropagation();
          }}
          onClick={(event) => {
            event.stopPropagation();
            onRemove?.(event);
          }}
          className={
            removeMode === "always"
              ? "-mr-0.5 inline-flex size-3.5 shrink-0 items-center justify-center rounded-xs text-current/70 transition-colors hover:text-current focus-visible:ring-1 focus-visible:ring-ring focus-visible:outline-none"
              : tagRemoveVariants({ variant })
          }
        >
          <XIcon className="pointer-events-none size-3" aria-hidden="true" />
        </button>
      )}
    </span>
  );
}

export { Tag, tagRemoveVariants, tagVariants };
