"use client";

import * as React from "react";
import type { IconHandle } from "@animateicons/react";
import {
  LazyMotion,
  domAnimation,
  m,
  useAnimation,
  useReducedMotion,
  type HTMLMotionProps,
  type Variants,
} from "motion/react";
import { cn } from "@/lib/utils";

/** Props accepted by the custom stroke-draw {@link PlusIcon}. */
export interface AnimatedPlusIconProps extends Omit<HTMLMotionProps<"div">, "ref"> {
  /** Imperative animation handle ref consumed by `useAnimatedIcon`. */
  ref?: React.Ref<IconHandle>;
  /** Rendered SVG width and height in pixels (default: `24`). */
  size?: number;
  /** Relative duration multiplier applied to stroke transitions (default: `1`). */
  duration?: number;
  /** Enables or disables hover fallback playback (default: `true`). */
  isAnimated?: boolean;
  /** Optional stroke color override applied on the wrapper element. */
  color?: string;
  /** Slot identifier propagated by `useAnimatedIcon`. */
  "data-slot"?: string;
  /** Indicates whether parent hover triggers icon animation. */
  "data-animated-hover"?: "true" | "false";
}

/**
 * Lucide-spec animated plus icon that draws the horizontal stroke first and then the vertical stroke.
 */
function PlusIcon({
  ref,
  onMouseEnter,
  onMouseLeave,
  className,
  size = 24,
  duration = 1,
  isAnimated = true,
  color,
  style,
  ...props
}: AnimatedPlusIconProps): React.JSX.Element {
  const controls = useAnimation();
  const isReduced = Boolean(useReducedMotion());
  const isControlled = ref !== undefined && ref !== null;

  React.useImperativeHandle(
    ref,
    () => ({
      startAnimation: () => {
        void controls.start(isReduced ? "normal" : "animate");
      },
      stopAnimation: () => {
        void controls.start("normal");
      },
    }),
    [controls, isReduced],
  );

  const handleMouseEnter = React.useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      if (isControlled) {
        onMouseEnter?.(event);

        return;
      }

      if (isAnimated && !isReduced) {
        void controls.start("animate");
      }
    },
    [controls, isAnimated, isControlled, isReduced, onMouseEnter],
  );

  const handleMouseLeave = React.useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      if (isControlled) {
        onMouseLeave?.(event);

        return;
      }

      void controls.start("normal");
    },
    [controls, isControlled, onMouseLeave],
  );

  const horizontalVariants = React.useMemo<Variants>(
    () => ({
      normal: {
        pathLength: 1,
        opacity: 1,
        transition: { duration: 0.15 * duration },
      },
      animate: {
        pathLength: [0, 1, 1],
        opacity: [0, 1, 1],
        transition: {
          pathLength: { duration: 0.52 * duration, times: [0, 0.5, 1], ease: "easeOut" },
          opacity: { duration: 0.52 * duration, times: [0, 0.05, 1], ease: "linear" },
        },
      },
    }),
    [duration],
  );

  const verticalVariants = React.useMemo<Variants>(
    () => ({
      normal: {
        pathLength: 1,
        opacity: 1,
        transition: { duration: 0.15 * duration },
      },
      animate: {
        pathLength: [0, 0, 1],
        opacity: [0, 0, 1, 1],
        transition: {
          pathLength: { duration: 0.52 * duration, times: [0, 0.46, 1], ease: "easeOut" },
          opacity: { duration: 0.52 * duration, times: [0, 0.46, 0.5, 1], ease: "linear" },
        },
      },
    }),
    [duration],
  );

  return (
    <LazyMotion features={domAnimation} strict>
      <m.div
        className={cn("inline-flex items-center justify-center", className)}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        style={{ color, ...style }}
        {...props}
      >
        <m.svg
          xmlns="http://www.w3.org/2000/svg"
          width={size}
          height={size}
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2}
          strokeLinecap="round"
          strokeLinejoin="round"
          animate={controls}
          initial="normal"
        >
          <m.path d="M5 12h14" variants={horizontalVariants} />
          <m.path d="M12 5v14" variants={verticalVariants} />
        </m.svg>
      </m.div>
    </LazyMotion>
  );
}

export { PlusIcon };
