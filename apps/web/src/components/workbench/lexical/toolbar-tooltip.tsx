import {
  memo,
  useEffect,
  useRef,
  type ComponentPropsWithoutRef,
  type MouseEvent,
  type ReactNode,
} from "react";
import { Tooltip as BaseTooltip } from "@base-ui/react/tooltip";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

const ACTIVE_TOOLBAR_BUTTON_CLASS =
  "bg-primary/12 text-primary ring-1 ring-inset ring-primary/25 hover:bg-primary/18 hover:text-primary dark:bg-primary/20 dark:text-primary dark:ring-primary/35";

export interface ToolbarIconButtonProps extends Omit<
  ComponentPropsWithoutRef<typeof Button>,
  "children" | "size"
> {
  label: string;
  active?: boolean;
  children: ReactNode;
}

export const ToolbarIconButton = memo(function ToolbarIconButton({
  label,
  active,
  variant = "ghost",
  className,
  disabled,
  onClick,
  onMouseDown,
  children,
  ...buttonProps
}: ToolbarIconButtonProps) {
  const skipNextClickRef = useRef(false);
  const clearSkipTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (clearSkipTimerRef.current !== null) {
        clearTimeout(clearSkipTimerRef.current);
      }
    };
  }, []);

  const clearSkipTimer = () => {
    if (clearSkipTimerRef.current !== null) {
      clearTimeout(clearSkipTimerRef.current);
      clearSkipTimerRef.current = null;
    }
  };

  return (
    <BaseTooltip.Root disableHoverablePopup>
      <BaseTooltip.Trigger
        closeOnClick={false}
        render={
          <Button
            type="button"
            variant={active ? "ghost" : variant}
            size="icon-xs"
            disabled={disabled}
            aria-label={label}
            aria-pressed={active}
            className={cn(
              "transition-colors duration-75 active:translate-y-0",
              active && ACTIVE_TOOLBAR_BUTTON_CLASS,
              className,
            )}
            onMouseDown={(event: MouseEvent<HTMLButtonElement>) => {
              event.preventDefault();
              // SAFETY: Base UI's `render` Button accepts standard React `MouseEvent<HTMLButtonElement>`.
              onMouseDown?.(event as Parameters<NonNullable<typeof onMouseDown>>[0]);

              if (!disabled && event.button === 0 && onClick) {
                skipNextClickRef.current = true;
                clearSkipTimer();
                clearSkipTimerRef.current = setTimeout(() => {
                  skipNextClickRef.current = false;
                  clearSkipTimerRef.current = null;
                }, 400);
                // SAFETY: Base UI's `render` Button accepts standard React `MouseEvent<HTMLButtonElement>`.
                onClick(event as Parameters<NonNullable<typeof onClick>>[0]);
              }
            }}
            onClick={(event: MouseEvent<HTMLButtonElement>) => {
              if (skipNextClickRef.current && event.detail !== 0) {
                skipNextClickRef.current = false;
                clearSkipTimer();

                return;
              }

              skipNextClickRef.current = false;
              clearSkipTimer();
              // SAFETY: Base UI's `render` Button accepts standard React `MouseEvent<HTMLButtonElement>`.
              onClick?.(event as Parameters<NonNullable<typeof onClick>>[0]);
            }}
            {...buttonProps}
          >
            {children}
          </Button>
        }
      />
      <BaseTooltip.Portal>
        <BaseTooltip.Positioner
          side="top"
          sideOffset={6}
          className="pointer-events-none isolate z-50"
        >
          <BaseTooltip.Popup
            data-slot="tooltip-content"
            className="pointer-events-none z-50 inline-flex w-fit max-w-xs items-center gap-1.5 rounded-md bg-foreground px-2.5 py-1 text-xs text-background shadow-sm"
          >
            {label}
            <BaseTooltip.Arrow className="pointer-events-none z-50 size-2.5 translate-y-[calc(-50%-2px)] rotate-45 rounded-[2px] bg-foreground fill-foreground data-[side=bottom]:top-1 data-[side=top]:-bottom-2.5" />
          </BaseTooltip.Popup>
        </BaseTooltip.Positioner>
      </BaseTooltip.Portal>
    </BaseTooltip.Root>
  );
});
