"use client";

import * as React from "react";
import { XIcon } from "@animateicons/react/lucide";
import { Toast as ToastPrimitive } from "@animate-ui/react/primitives/base-ui/toast";
import { cn, isDataRecord, isFunction, type DataValue } from "@/lib/utils";

import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  CircleCheckIcon,
  InfoIcon,
  TriangleAlertIcon,
  OctagonXIcon,
  Loader2Icon,
} from "lucide-react";

const toast = ToastPrimitive.createToastManager();

const DEFAULT_DESCRIPTION_MAX_LINES = 3;

const ToastItemContext = React.createContext<ToastPrimitive.Root.ToastObject | null>(null);

function normalizeMaxLines(maxLines: number | null | undefined): number | null {
  if (maxLines === undefined) {
    return DEFAULT_DESCRIPTION_MAX_LINES;
  }

  if (maxLines === null || !Number.isFinite(maxLines) || maxLines <= 0) {
    return null;
  }

  return Math.floor(maxLines);
}

function isStyleFunction(
  style: ToastPrimitive.Description.Props["style"],
): style is (state: ToastPrimitive.Description.State) => React.CSSProperties | undefined {
  return typeof style === "function";
}

function isMaxLinesOption(value: unknown): value is number | null {
  return value === null || (typeof value === "number" && !Number.isNaN(value));
}

function resolveToastItemMaxLines(
  toastItem: ToastPrimitive.Root.ToastObject,
  fallback: number | null | undefined,
): number | null | undefined {
  const data: DataValue | undefined = toastItem.data;

  if (isDataRecord(data)) {
    if ("descriptionMaxLines" in data && isMaxLinesOption(data.descriptionMaxLines)) {
      return data.descriptionMaxLines;
    }

    if ("maxLines" in data && isMaxLinesOption(data.maxLines)) {
      return data.maxLines;
    }
  }

  return fallback;
}

function ToastProvider({ ...props }: ToastPrimitive.Provider.Props) {
  return <ToastPrimitive.Provider {...props} />;
}

function ToastPortal({ ...props }: ToastPrimitive.Portal.Props) {
  return <ToastPrimitive.Portal data-slot="toast-portal" {...props} />;
}

function ToastViewport({ className, ...props }: ToastPrimitive.Viewport.Props) {
  return (
    <ToastPrimitive.Viewport
      data-slot="toast-viewport"
      className={cn(
        "pointer-events-none fixed inset-x-4 bottom-4 z-[100] mx-auto w-auto max-w-sm outline-none sm:right-4 sm:left-auto sm:mx-0 sm:w-full",
        className,
      )}
      {...props}
    />
  );
}

function Toast({ className, ...props }: ToastPrimitive.Root.Props) {
  return (
    <ToastItemContext value={props.toast}>
      <ToastPrimitive.Root
        data-slot="toast"
        className={cn(
          "group/toast pointer-events-auto absolute right-0 bottom-0 z-[calc(1000-var(--toast-index))] w-full origin-bottom rounded-2xl border bg-popover text-popover-foreground shadow-lg will-change-transform outline-none select-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50",
          "[--gap:0.75rem] [--height:var(--toast-frontmost-height,var(--toast-height))]",
          "h-(--height)",
          "after:absolute after:top-full after:left-0 after:h-[calc(var(--gap)+1px)] after:w-full after:content-['']",
          "data-expanded:h-(--toast-height)",
          "data-limited:opacity-0",
          className,
        )}
        {...props}
      />
    </ToastItemContext>
  );
}

function ToastContent({ className, ...props }: ToastPrimitive.Content.Props) {
  return (
    <ToastPrimitive.Content
      data-slot="toast-content"
      className={cn(
        "flex h-full items-center gap-3 overflow-hidden p-4 data-behind:opacity-0 data-expanded:opacity-100",
        className,
      )}
      {...props}
    />
  );
}

function ToastTitle({ className, ...props }: ToastPrimitive.Title.Props) {
  return (
    <ToastPrimitive.Title
      data-slot="toast-title"
      className={cn("text-sm font-medium wrap-anywhere", className)}
      {...props}
    />
  );
}

function ToastDescription({
  className,
  style,
  children,
  ref,
  maxLines = DEFAULT_DESCRIPTION_MAX_LINES,
  ...props
}: ToastPrimitive.Description.Props & {
  /** Maximum lines before clamping with ellipsis and tooltip (`null` or `<= 0` for unlimited). */
  maxLines?: number | null;
}) {
  const toastItem = React.useContext(ToastItemContext);
  const clampedLines = normalizeMaxLines(maxLines);
  const resolvedContent = children ?? toastItem?.description;

  const hasContent =
    resolvedContent !== null &&
    resolvedContent !== undefined &&
    resolvedContent !== false &&
    resolvedContent !== "";

  const descriptionRef = React.useRef<HTMLParagraphElement | null>(null);
  const [isTruncated, setIsTruncated] = React.useState(false);

  const mergedRef = React.useCallback(
    (node: HTMLParagraphElement | null) => {
      descriptionRef.current = node;

      if (!ref) {
        return;
      }

      if (isFunction(ref)) {
        ref(node);

        return;
      }

      ref.current = node;
    },
    [ref],
  );

  React.useLayoutEffect(() => {
    const el = descriptionRef.current;

    if (!el || clampedLines === null || !hasContent) {
      setIsTruncated(false);

      return;
    }

    const measure = () => {
      const next = el.scrollHeight > el.clientHeight + 1 || el.scrollWidth > el.clientWidth + 1;
      setIsTruncated((prev) => (prev === next ? prev : next));
    };

    measure();

    if (globalThis.ResizeObserver === undefined) {
      return;
    }

    const observer = new ResizeObserver(measure);
    observer.observe(el);

    return () => {
      observer.disconnect();
    };
  }, [clampedLines, hasContent, resolvedContent]);

  const mergedStyle: ToastPrimitive.Description.Props["style"] = React.useMemo(() => {
    if (clampedLines === null) {
      return style;
    }

    const clampStyle: React.CSSProperties = {
      display: "-webkit-box",
      WebkitBoxOrient: "vertical",
      WebkitLineClamp: clampedLines,
      overflow: "hidden",
    };

    if (!style) {
      return clampStyle;
    }

    if (isStyleFunction(style)) {
      return (state) => ({
        ...clampStyle,
        ...style(state),
      });
    }

    return {
      ...clampStyle,
      ...style,
    };
  }, [clampedLines, style]);

  const descriptionElement = (
    <ToastPrimitive.Description
      ref={mergedRef}
      data-slot="toast-description"
      className={cn("text-sm text-muted-foreground wrap-anywhere", className)}
      style={mergedStyle}
      {...props}
    >
      {children}
    </ToastPrimitive.Description>
  );

  if (clampedLines === null || !hasContent) {
    return descriptionElement;
  }

  return (
    <Tooltip disabled={!isTruncated}>
      <TooltipTrigger delay={200} render={descriptionElement} />
      {isTruncated ? (
        <TooltipContent side="top" positionerClassName="z-[150]" className="max-w-sm wrap-anywhere">
          {resolvedContent}
        </TooltipContent>
      ) : null}
    </Tooltip>
  );
}

function ToastAction({
  className,
  render = <Button variant="outline" size="sm" />,
  ...props
}: ToastPrimitive.Action.Props) {
  return (
    <ToastPrimitive.Action
      data-slot="toast-action"
      render={render}
      className={cn("shrink-0", className)}
      {...props}
    />
  );
}

function ToastClose({
  className,
  children,
  render = <Button variant="plain" size="icon-sm" />,
  onMouseEnter,
  onMouseLeave,
  ...props
}: ToastPrimitive.Close.Props) {
  const closeIcon = useAnimatedIcon({ initial: false, hover: true });

  return (
    <ToastPrimitive.Close
      data-slot="toast-close"
      aria-label="Close toast"
      render={render}
      className={cn(
        "relative shrink-0 after:absolute after:-inset-2 after:content-['']",
        className,
      )}
      {...closeIcon.getTriggerProps({ onMouseEnter, onMouseLeave })}
      {...props}
    >
      {children ?? <XIcon {...closeIcon.iconProps} size={16} />}
    </ToastPrimitive.Close>
  );
}

function ToastIcon({ type }: { type: string | undefined }) {
  let icon: React.ReactNode = null;

  if (type === "success") {
    icon = <CircleCheckIcon aria-hidden="true" />;
  }

  if (type === "info") {
    icon = <InfoIcon aria-hidden="true" />;
  }

  if (type === "warning") {
    icon = <TriangleAlertIcon aria-hidden="true" />;
  }

  if (type === "error") {
    icon = <OctagonXIcon className="text-destructive" aria-hidden="true" />;
  }

  if (type === "loading") {
    icon = <Loader2Icon className="animate-spin" aria-hidden="true" />;
  }

  if (!icon) {
    return null;
  }

  return (
    <span
      data-slot="toast-icon"
      className="shrink-0 [&_svg]:pointer-events-none [&_svg:not([class*='size-'])]:size-4"
    >
      {icon}
    </span>
  );
}

function ToastList({ descriptionMaxLines }: { descriptionMaxLines?: number | null }) {
  const { toasts } = ToastPrimitive.useToastManager();

  return toasts.map((toastItem) => (
    <Toast key={toastItem.id} toast={toastItem}>
      <ToastContent>
        <ToastIcon type={toastItem.type} />
        <div className="flex min-w-0 flex-1 flex-col gap-1 overflow-hidden">
          <ToastTitle />
          <ToastDescription maxLines={resolveToastItemMaxLines(toastItem, descriptionMaxLines)} />
        </div>
        <ToastAction />
        <ToastClose />
      </ToastContent>
    </Toast>
  ));
}

function Toaster({
  children,
  toastManager = toast,
  viewportClassName,
  descriptionMaxLines,
  ...props
}: ToastPrimitive.Provider.Props & {
  viewportClassName?: string;
  /** Maximum description lines before clamping with ellipsis and tooltip (`null` or `<= 0` for unlimited). */
  descriptionMaxLines?: number | null;
}) {
  return (
    <ToastProvider toastManager={toastManager} {...props}>
      {children}
      <ToastPortal>
        <ToastViewport className={viewportClassName}>
          <ToastList descriptionMaxLines={descriptionMaxLines} />
        </ToastViewport>
      </ToastPortal>
    </ToastProvider>
  );
}

const createToastManager = ToastPrimitive.createToastManager;
const useToastManager = ToastPrimitive.useToastManager;

export {
  Toaster,
  Toast,
  ToastAction,
  ToastClose,
  ToastContent,
  ToastDescription,
  ToastPortal,
  ToastProvider,
  ToastTitle,
  ToastViewport,
  createToastManager,
  toast,
  useToastManager,
};
