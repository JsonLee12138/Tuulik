"use client";

import * as React from "react";
import { useIconHover, type IconHandle } from "@animateicons/react";
import { isFunction } from "@/lib/utils";

let sharedObserver: IntersectionObserver | null = null;
const observerCallbacks = new WeakMap<Element, () => void>();
let activeObserverCount = 0;

function unobserveElement(element: Element): void {
  if (!observerCallbacks.has(element)) {
    return;
  }

  observerCallbacks.delete(element);
  sharedObserver?.unobserve(element);
  activeObserverCount = Math.max(0, activeObserverCount - 1);

  if (activeObserverCount === 0 && sharedObserver) {
    sharedObserver.disconnect();
    sharedObserver = null;
  }
}

function getSharedObserver(): IntersectionObserver | null {
  if (globalThis.IntersectionObserver === undefined) {
    return null;
  }

  if (!sharedObserver) {
    sharedObserver = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) {
            continue;
          }

          const callback = observerCallbacks.get(entry.target);

          if (callback) {
            unobserveElement(entry.target);
            callback();
          }
        }
      },
      { threshold: 0.2 },
    );
  }

  return sharedObserver;
}

function observeViewportOnce(element: Element, onEnter: () => void): () => void {
  if (observerCallbacks.has(element)) {
    unobserveElement(element);
  }

  const observer = getSharedObserver();

  if (!observer) {
    return () => {};
  }

  observerCallbacks.set(element, onEnter);
  activeObserverCount += 1;
  observer.observe(element);

  return () => {
    unobserveElement(element);
  };
}

function assignRef<T extends HTMLElement>(ref: React.Ref<T> | undefined, node: T | null): void {
  if (!ref) {
    return;
  }

  if (isFunction(ref)) {
    ref(node);

    return;
  }

  ref.current = node;
}

export interface UseAnimatedIconOptions {
  /** Plays the icon animation once when the trigger enters the viewport (default: `true`). */
  initial?: boolean;
  /** Plays the icon animation when hovering the parent trigger (default: `true`). */
  hover?: boolean;
  /** Plays the icon animation when clicking the parent trigger (default: `false`). */
  click?: boolean;
  /** Enables or disables animations (e.g. pass `!disabled`, default: `true`). */
  enabled?: boolean;
  /** Controlled state: transitions `false -> true` call `start()`, `true -> false` call `stop()`. */
  animating?: boolean;
}

export interface AnimatedIconProps {
  ref: React.RefObject<IconHandle | null>;
  "data-slot": "animated-icon";
  "data-animated-hover": "true" | "false";
  "aria-hidden": true;
  isAnimated: boolean;
}

export interface AnimatedIconTriggerProps<T extends HTMLElement = HTMLElement> {
  ref?: React.Ref<T>;
  onMouseEnter?: React.MouseEventHandler<T>;
  onMouseLeave?: React.MouseEventHandler<T>;
  onClick?: React.MouseEventHandler<T>;
}

export interface AnimatedIconTriggerResult<T extends HTMLElement = HTMLElement> {
  ref?: React.RefCallback<T>;
  onMouseEnter?: React.MouseEventHandler<T>;
  onMouseLeave?: React.MouseEventHandler<T>;
  onClick?: React.MouseEventHandler<T>;
}

export interface UseAnimatedIconResult {
  /** Props to spread directly onto an `@animateicons/react/lucide` icon component. */
  iconProps: AnimatedIconProps;
  /** Convenience trigger props for elements without custom ref or mouse/click handlers. */
  triggerProps: AnimatedIconTriggerResult<HTMLElement>;
  /** Prop-getter that safely chains caller `ref`, `onMouseEnter`, `onMouseLeave`, and `onClick`. */
  getTriggerProps: <T extends HTMLElement = HTMLElement>(
    props?: AnimatedIconTriggerProps<T>,
  ) => AnimatedIconTriggerResult<T>;
  /** Imperatively starts the icon animation. */
  start: () => void;
  /** Imperatively stops the icon animation. */
  stop: () => void;
}

/**
 * Coordinates `@animateicons/react` icon animations with a module-level singleton
 * `IntersectionObserver` for viewport-entry `initial` playback, parent `hover`/`click`
 * triggers via `useIconHover`, controlled `animating` state, and manual `start()`/`stop()`.
 */
export function useAnimatedIcon(options: UseAnimatedIconOptions = {}): UseAnimatedIconResult {
  const { initial = true, hover = true, click = false, enabled = true, animating } = options;

  const hoverTrigger = hover && click ? "both" : click ? "click" : "hover";

  const { ref: iconRef, triggerProps: rawTriggerProps } = useIconHover({
    trigger: hoverTrigger,
  });

  const enabledRef = React.useRef(enabled);
  const initialTriggeredRef = React.useRef(false);
  const cleanupObserverRef = React.useRef<(() => void) | null>(null);
  const prevAnimatingRef = React.useRef(animating);

  React.useLayoutEffect(() => {
    enabledRef.current = enabled;
  }, [enabled]);

  const start = React.useCallback(() => {
    if (!enabledRef.current) {
      return;
    }

    iconRef.current?.startAnimation();
  }, [iconRef]);

  const stop = React.useCallback(() => {
    iconRef.current?.stopAnimation();
  }, [iconRef]);

  React.useEffect(() => {
    const prev = prevAnimatingRef.current;
    prevAnimatingRef.current = animating;

    if (animating === true && enabled) {
      start();
    } else if (prev === true && animating === false) {
      stop();
    }
  }, [animating, enabled, start, stop]);

  React.useEffect(() => {
    return () => {
      cleanupObserverRef.current?.();
      cleanupObserverRef.current = null;
    };
  }, []);

  const observeRef = React.useCallback(
    (node: Element | null) => {
      cleanupObserverRef.current?.();
      cleanupObserverRef.current = null;

      if (!node || !initial || !enabled || initialTriggeredRef.current) {
        return;
      }

      cleanupObserverRef.current = observeViewportOnce(node, () => {
        initialTriggeredRef.current = true;
        start();
      });
    },
    [enabled, initial, start],
  );

  const shouldObserve = initial && enabled;
  const shouldHover = hover && enabled;
  const shouldClick = click && enabled;
  const rawMouseEnter = rawTriggerProps.onMouseEnter;
  const rawMouseLeave = rawTriggerProps.onMouseLeave;
  const rawClick = rawTriggerProps.onClick;

  const getTriggerProps = React.useCallback(
    <T extends HTMLElement = HTMLElement>(
      props: AnimatedIconTriggerProps<T> = {},
    ): AnimatedIconTriggerResult<T> => {
      const { ref: callerRef, onMouseEnter, onMouseLeave, onClick } = props;

      const mergedRef: React.RefCallback<T> | undefined =
        shouldObserve || callerRef !== undefined
          ? (node: T | null) => {
              if (shouldObserve) {
                observeRef(node);
              }

              assignRef(callerRef, node);
            }
          : undefined;

      const mergedMouseEnter: React.MouseEventHandler<T> | undefined =
        shouldHover || onMouseEnter
          ? (event) => {
              if (shouldHover) {
                rawMouseEnter?.(event);
              }

              onMouseEnter?.(event);
            }
          : undefined;

      const mergedMouseLeave: React.MouseEventHandler<T> | undefined =
        shouldHover || onMouseLeave
          ? (event) => {
              if (shouldHover) {
                rawMouseLeave?.(event);
              }

              onMouseLeave?.(event);
            }
          : undefined;

      const mergedClick: React.MouseEventHandler<T> | undefined =
        shouldClick || onClick
          ? (event) => {
              if (shouldClick) {
                rawClick?.(event);
              }

              onClick?.(event);
            }
          : undefined;

      return {
        ...(mergedRef !== undefined ? { ref: mergedRef } : undefined),
        ...(mergedMouseEnter !== undefined ? { onMouseEnter: mergedMouseEnter } : undefined),
        ...(mergedMouseLeave !== undefined ? { onMouseLeave: mergedMouseLeave } : undefined),
        ...(mergedClick !== undefined ? { onClick: mergedClick } : undefined),
      };
    },
    [observeRef, rawClick, rawMouseEnter, rawMouseLeave, shouldClick, shouldHover, shouldObserve],
  );

  const triggerProps = React.useMemo<AnimatedIconTriggerResult<HTMLElement>>(
    () => ({
      ...(shouldObserve ? { ref: observeRef } : undefined),
      ...(shouldHover && rawMouseEnter ? { onMouseEnter: rawMouseEnter } : undefined),
      ...(shouldHover && rawMouseLeave ? { onMouseLeave: rawMouseLeave } : undefined),
      ...(shouldClick && rawClick ? { onClick: rawClick } : undefined),
    }),
    [observeRef, rawClick, rawMouseEnter, rawMouseLeave, shouldClick, shouldHover, shouldObserve],
  );

  const iconProps = React.useMemo<AnimatedIconProps>(
    () => ({
      ref: iconRef,
      "data-slot": "animated-icon",
      "data-animated-hover": shouldHover ? "true" : "false",
      "aria-hidden": true,
      isAnimated: enabled,
    }),
    [enabled, iconRef, shouldHover],
  );

  return {
    iconProps,
    triggerProps,
    getTriggerProps,
    start,
    stop,
  };
}
