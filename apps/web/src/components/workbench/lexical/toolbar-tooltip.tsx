import { memo, type ComponentPropsWithoutRef, type ReactNode } from "react";
import { Tooltip as BaseTooltip } from "@base-ui/react/tooltip";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

export const ACTIVE_TOOLBAR_BUTTON_CLASS =
  "bg-primary/12 text-primary ring-1 ring-inset ring-primary/25 hover:bg-primary/18 hover:text-primary dark:bg-primary/20 dark:text-primary dark:ring-primary/35";

export interface ToolbarIconButtonProps
  extends Omit<ComponentPropsWithoutRef<typeof Button>, "children" | "size"> {
  label: string;
  active?: boolean;
  children: ReactNode;
}

export const ToolbarIconButton = memo(function ToolbarIconButton({
  label,
  active,
  variant = "ghost",
  className,
  onMouseDown,
  children,
  ...buttonProps
}: ToolbarIconButtonProps) {
  return (
    <BaseTooltip.Root>
      <BaseTooltip.Trigger
        render={
          <Button
            type="button"
            variant={active ? "ghost" : variant}
            size="icon-xs"
            aria-label={label}
            aria-pressed={active}
            className={cn(
              "transition-colors duration-75",
              active && ACTIVE_TOOLBAR_BUTTON_CLASS,
              className,
            )}
            onMouseDown={(event) => {
              event.preventDefault();
              onMouseDown?.(event);
            }}
            {...buttonProps}
          >
            {children}
          </Button>
        }
      />
      <BaseTooltip.Portal>
        <BaseTooltip.Positioner side="top" sideOffset={4} className="isolate z-50">
          <BaseTooltip.Popup
            data-slot="tooltip-content"
            className="z-50 inline-flex w-fit max-w-xs items-center gap-1.5 rounded-md bg-foreground px-2.5 py-1 text-xs text-background shadow-sm"
          >
            {label}
            <BaseTooltip.Arrow className="z-50 size-2.5 translate-y-[calc(-50%-2px)] rotate-45 rounded-[2px] bg-foreground fill-foreground data-[side=top]:-bottom-2.5" />
          </BaseTooltip.Popup>
        </BaseTooltip.Positioner>
      </BaseTooltip.Portal>
    </BaseTooltip.Root>
  );
});
