"use client";

import * as React from "react";
import { ArrowDownIcon } from "@animateicons/react/lucide";
import {
  MessageScroller as MessageScrollerPrimitive,
  useMessageScroller,
  useMessageScrollerScrollable,
} from "@shadcn/react/message-scroller";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { scrollFadeStyles } from "@/lib/scroll-fade";
import { cn } from "@/lib/utils";

function MessageScrollerProvider(
  props: React.ComponentProps<typeof MessageScrollerPrimitive.Provider>,
) {
  return <MessageScrollerPrimitive.Provider {...props} />;
}

function MessageScroller({
  className,
  ...props
}: React.ComponentProps<typeof MessageScrollerPrimitive.Root>) {
  return (
    <MessageScrollerPrimitive.Root
      data-slot="message-scroller"
      className={cn(
        "group/message-scroller relative flex size-full min-h-0 flex-col overflow-hidden",
        className,
      )}
      {...props}
    />
  );
}

function MessageScrollerViewport({
  className,
  ...props
}: React.ComponentProps<typeof MessageScrollerPrimitive.Viewport>) {
  return (
    <MessageScrollerPrimitive.Viewport
      data-slot="message-scroller-viewport"
      className={cn(
        scrollFadeStyles.scrollFadeB,
        // Omit contain-content / content-visibility: auto because WKWebView can pause descendant CSS keyframe animations once scrolling settles.
        "size-full min-h-0 min-w-0 scrollbar-thin scrollbar-gutter-stable overflow-y-auto overscroll-contain data-autoscrolling:scrollbar-thumb-transparent data-autoscrolling:scrollbar-track-transparent data-pending-scroll:invisible",
        className,
      )}
      {...props}
    />
  );
}

function MessageScrollerContent({
  className,
  ...props
}: React.ComponentProps<typeof MessageScrollerPrimitive.Content>) {
  return (
    <MessageScrollerPrimitive.Content
      data-slot="message-scroller-content"
      className={cn("flex h-max min-h-full flex-col gap-6", className)}
      {...props}
    />
  );
}

function MessageScrollerItem({
  className,
  scrollAnchor = false,
  ...props
}: React.ComponentProps<typeof MessageScrollerPrimitive.Item>) {
  return (
    <MessageScrollerPrimitive.Item
      data-slot="message-scroller-item"
      scrollAnchor={scrollAnchor}
      className={cn("min-w-0 shrink-0", className)}
      {...props}
    />
  );
}

function MessageScrollerScrollButton({
  className,
  ...props
}: Omit<React.ComponentProps<"button">, "children">) {
  const { end: canScrollToBottom } = useMessageScrollerScrollable();
  const { scrollToEnd } = useMessageScroller();
  const arrowIcon = useAnimatedIcon({ initial: false, hover: true });

  return (
    <Tooltip open={canScrollToBottom ? undefined : false}>
      <TooltipTrigger
        render={
          <button
            type="button"
            data-slot="message-scroller-scroll-button"
            data-testid="assistant-scroll-to-bottom"
            data-visible={canScrollToBottom ? "true" : "false"}
            aria-hidden={!canScrollToBottom}
            aria-label="回到底部"
            tabIndex={canScrollToBottom ? 0 : -1}
            onClick={(e) => {
              e.currentTarget.blur();
              scrollToEnd({ behavior: "smooth" });
            }}
            {...arrowIcon.triggerProps}
            {...props}
            className={cn(
              "absolute bottom-3 left-1/2 z-10 flex size-8 -translate-x-1/2 items-center justify-center rounded-full border border-border/80 bg-popover/95 text-foreground shadow-md backdrop-blur-sm transition-all duration-150 hover:bg-accent",
              canScrollToBottom
                ? "translate-y-0 opacity-100"
                : "pointer-events-none translate-y-1 opacity-0",
              className,
            )}
          />
        }
      >
        <ArrowDownIcon size={15} className="size-4" {...arrowIcon.iconProps} />
      </TooltipTrigger>
      <TooltipContent side="top">回到底部</TooltipContent>
    </Tooltip>
  );
}

export {
  MessageScrollerProvider,
  MessageScroller,
  MessageScrollerViewport,
  MessageScrollerContent,
  MessageScrollerItem,
  MessageScrollerScrollButton,
};
