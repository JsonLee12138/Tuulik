import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { playBreezeChimeSound } from "@/lib/breeze-chime-sound";

export const PULL_REST_HEIGHT = 56;
export const PULL_TRIGGER_THRESHOLD = 64;
export const PULL_MAX_DISTANCE = 88;
export const PULL_MIN_DISPLAY_MS = 400;
export const PULL_DONE_HOLD_MS = 220;
export const WHEEL_INERTIA_COOLDOWN_MS = 180;
export const WHEEL_RELEASE_TIMEOUT_MS = 140;

export type BreezePullPhase =
  | "idle"
  | "pulling"
  | "ready"
  | "refreshing"
  | "done";

export interface BezierPoint {
  x: number;
  y: number;
}

export interface QuadraticBezierCurve {
  p0: BezierPoint;
  p1: BezierPoint;
  p2: BezierPoint;
}

export interface WindChimeSpec {
  id: string;
  t: number;
  anchor: BezierPoint;
  upperStringLength: number;
  tubeWidth: number;
  tubeHeight: number;
  lowerStringLength: number;
  bobRadius: number;
  tailLength: number;
  totalDrop: number;
  readyAngleDeg: number;
  swayDelayMs: number;
}

export interface WindChimeGeometry {
  width: number;
  svgHeight: number;
  curve: QuadraticBezierCurve;
  ropePath: string;
  washPath: string;
  height: number;
  progress: number;
  chimes: ReadonlyArray<WindChimeSpec>;
}

export const DEFAULT_CHIME_STAGE_WIDTH = 360;
export const CHIME_CENTER_OFFSETS_PX = [-16, 0, 16] as const;

export function computeChimeCurveParams(
  width: number = DEFAULT_CHIME_STAGE_WIDTH,
): readonly [number, number, number] {
  const safeWidth =
    Number.isFinite(width) && width > 0 ? width : DEFAULT_CHIME_STAGE_WIDTH;
  const centerX = safeWidth / 2;
  return CHIME_CENTER_OFFSETS_PX.map((dx) =>
    Math.max(0.05, Math.min(0.95, (centerX + dx) / safeWidth)),
  ) as unknown as readonly [number, number, number];
}

export function evaluateQuadraticBezier(
  curve: QuadraticBezierCurve,
  t: number,
): BezierPoint {
  const clampedT = Math.max(0, Math.min(1, t));
  const oneMinusT = 1 - clampedT;
  return {
    x:
      oneMinusT * oneMinusT * curve.p0.x +
      2 * oneMinusT * clampedT * curve.p1.x +
      clampedT * clampedT * curve.p2.x,
    y:
      oneMinusT * oneMinusT * curve.p0.y +
      2 * oneMinusT * clampedT * curve.p1.y +
      clampedT * clampedT * curve.p2.y,
  };
}

export function computeWindChimeGeometry(
  phase: BreezePullPhase,
  pullDistance: number,
  reducedMotion: boolean,
  width: number = DEFAULT_CHIME_STAGE_WIDTH,
): WindChimeGeometry {
  const safeWidth =
    Number.isFinite(width) && width > 0 ? width : DEFAULT_CHIME_STAGE_WIDTH;
  const height =
    phase === "refreshing" || phase === "done"
      ? PULL_REST_HEIGHT
      : Math.max(0, Math.min(PULL_MAX_DISTANCE, pullDistance));
  const svgHeight = Math.max(PULL_REST_HEIGHT, Math.ceil(height));
  const progress = Math.max(0, Math.min(1, height / PULL_TRIGGER_THRESHOLD));

  const readyBounceSag = phase === "ready" && !reducedMotion ? 2.4 : 0;
  const refreshingTensionSag =
    phase === "refreshing" && !reducedMotion ? 1.2 : 0;
  const sag = 2 + height * 0.14 + readyBounceSag + refreshingTensionSag;

  const curve: QuadraticBezierCurve = {
    p0: { x: 0, y: 2 },
    p1: { x: safeWidth / 2, y: 2 + sag },
    p2: { x: safeWidth, y: 2 },
  };

  const ropePath = `M ${curve.p0.x} ${curve.p0.y} Q ${curve.p1.x} ${curve.p1.y}, ${curve.p2.x} ${curve.p2.y}`;
  const washPath = `${ropePath} L ${safeWidth} 0 L 0 0 Z`;
  const curveParams = computeChimeCurveParams(safeWidth);

  const chimeDefinitions: ReadonlyArray<{
    id: string;
    t: number;
    baseUpperString: number;
    extraUpperString: number;
    tubeWidth: number;
    baseTubeHeight: number;
    extraTubeHeight: number;
    baseLowerString: number;
    extraLowerString: number;
    bobRadius: number;
    baseTailLength: number;
    extraTailLength: number;
    readyAngleDeg: number;
    swayDelayMs: number;
  }> = [
    {
      id: "left",
      t: curveParams[0],
      baseUpperString: 4.0,
      extraUpperString: 2.0,
      tubeWidth: 2.3,
      baseTubeHeight: 11.5,
      extraTubeHeight: 2.5,
      baseLowerString: 2.5,
      extraLowerString: 1.0,
      bobRadius: 1.25,
      baseTailLength: 4.0,
      extraTailLength: 1.5,
      readyAngleDeg: -5.5,
      swayDelayMs: 0,
    },
    {
      id: "center",
      t: curveParams[1],
      baseUpperString: 5.5,
      extraUpperString: 2.5,
      tubeWidth: 2.5,
      baseTubeHeight: 14.5,
      extraTubeHeight: 3.5,
      baseLowerString: 3.5,
      extraLowerString: 1.0,
      bobRadius: 1.4,
      baseTailLength: 5.5,
      extraTailLength: 2.0,
      readyAngleDeg: 4.5,
      swayDelayMs: 150,
    },
    {
      id: "right",
      t: curveParams[2],
      baseUpperString: 4.5,
      extraUpperString: 2.2,
      tubeWidth: 2.3,
      baseTubeHeight: 12.5,
      extraTubeHeight: 3.0,
      baseLowerString: 3.0,
      extraLowerString: 1.0,
      bobRadius: 1.25,
      baseTailLength: 5.0,
      extraTailLength: 1.8,
      readyAngleDeg: -4,
      swayDelayMs: 300,
    },
  ];

  const chimes: WindChimeSpec[] = chimeDefinitions.map((def) => {
    const upperStringLength =
      def.baseUpperString + progress * def.extraUpperString;
    const tubeHeight = def.baseTubeHeight + progress * def.extraTubeHeight;
    const lowerStringLength =
      def.baseLowerString + progress * def.extraLowerString;
    const tailLength = def.baseTailLength + progress * def.extraTailLength;
    const totalDrop =
      upperStringLength + tubeHeight + lowerStringLength + tailLength;

    return {
      id: def.id,
      t: def.t,
      anchor: evaluateQuadraticBezier(curve, def.t),
      upperStringLength,
      tubeWidth: def.tubeWidth,
      tubeHeight,
      lowerStringLength,
      bobRadius: def.bobRadius,
      tailLength,
      totalDrop,
      readyAngleDeg: def.readyAngleDeg,
      swayDelayMs: def.swayDelayMs,
    };
  });

  return {
    width: safeWidth,
    svgHeight,
    curve,
    ropePath,
    washPath,
    height,
    progress,
    chimes,
  };
}

export function computePullDamping(
  accum: number,
  maxPull: number = PULL_MAX_DISTANCE,
): number {
  if (accum <= 0 || maxPull <= 0) {
    return 0;
  }
  return maxPull * (1 - Math.exp(-(accum * 0.45) / maxPull));
}

export function hasUnscrolledNestedScrollable(
  target: EventTarget | null,
  container: HTMLElement,
): boolean {
  let current: HTMLElement | null =
    target instanceof HTMLElement
      ? target
      : target instanceof Node
        ? target.parentElement
        : null;

  while (current && current !== container) {
    const style = window.getComputedStyle(current);
    const overflowY = style.overflowY;
    const isScrollableY =
      overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay";
    if (
      isScrollableY &&
      current.scrollHeight > current.clientHeight + 1 &&
      current.scrollTop > 0.5
    ) {
      return true;
    }
    current = current.parentElement;
  }
  return false;
}

export function usePrefersReducedMotion(): boolean {
  const [reducedMotion, setReducedMotion] = useState<boolean>(() => {
    if (typeof window === "undefined" || !window.matchMedia) {
      return false;
    }
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  });

  useEffect(() => {
    if (typeof window === "undefined" || !window.matchMedia) {
      return;
    }
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = (event: MediaQueryListEvent) => {
      setReducedMotion(event.matches);
    };
    if (typeof mq.addEventListener === "function") {
      mq.addEventListener("change", onChange);
      return () => mq.removeEventListener("change", onChange);
    }
    mq.addListener(onChange);
    return () => mq.removeListener(onChange);
  }, []);

  return reducedMotion;
}

export type BreezePullRefreshResult =
  | boolean
  | number
  | { ok: boolean; fetchedCount?: number }
  | void;

export interface UseBreezePullRefreshOptions {
  scrollRef: RefObject<HTMLElement | null>;
  isSyncing: boolean;
  disabled?: boolean;
  onRefresh: () => Promise<BreezePullRefreshResult> | BreezePullRefreshResult;
}

export interface BreezePullRefreshState {
  phase: BreezePullPhase;
  pullDistance: number;
  fetchedCount: number | null;
  reducedMotion: boolean;
}

export function useBreezePullRefresh({
  scrollRef,
  isSyncing,
  disabled = false,
  onRefresh,
}: UseBreezePullRefreshOptions): BreezePullRefreshState {
  const reducedMotion = usePrefersReducedMotion();
  const [phase, setPhase] = useState<BreezePullPhase>("idle");
  const [pullDistance, setPullDistance] = useState(0);
  const [fetchedCount, setFetchedCount] = useState<number | null>(null);

  const phaseRef = useRef<BreezePullPhase>("idle");
  const pullDistanceRef = useRef(0);
  const accumRef = useRef(0);
  const lastKnownScrollTopRef = useRef(0);
  const lastReachedTopAtRef = useRef(-Infinity);
  const releaseTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const minDisplayTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const doneTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refreshStartedAtRef = useRef(0);
  const reusingRunningSyncRef = useRef(false);
  const touchStartYRef = useRef(0);
  const touchActiveRef = useRef(false);
  const isMountedRef = useRef(true);

  const isSyncingRef = useRef(isSyncing);
  const onRefreshRef = useRef(onRefresh);
  const disabledRef = useRef(disabled);

  useEffect(() => {
    isSyncingRef.current = isSyncing;
    onRefreshRef.current = onRefresh;
    disabledRef.current = disabled;
  }, [disabled, isSyncing, onRefresh]);

  const updatePhase = useCallback((next: BreezePullPhase) => {
    phaseRef.current = next;
    setPhase(next);
  }, []);

  const updateDistance = useCallback((next: number) => {
    pullDistanceRef.current = next;
    setPullDistance(next);
  }, []);

  const clearReleaseTimer = useCallback(() => {
    if (releaseTimerRef.current !== null) {
      clearTimeout(releaseTimerRef.current);
      releaseTimerRef.current = null;
    }
  }, []);

  const clearCompletionTimers = useCallback(() => {
    if (minDisplayTimerRef.current !== null) {
      clearTimeout(minDisplayTimerRef.current);
      minDisplayTimerRef.current = null;
    }
    if (doneTimerRef.current !== null) {
      clearTimeout(doneTimerRef.current);
      doneTimerRef.current = null;
    }
  }, []);

  const resetToIdle = useCallback(() => {
    accumRef.current = 0;
    reusingRunningSyncRef.current = false;
    updateDistance(0);
    updatePhase("idle");
    setFetchedCount(null);
  }, [updateDistance, updatePhase]);

  const finishRefresh = useCallback(
    (count: number | null, succeeded: boolean) => {
      if (!isMountedRef.current) {
        return;
      }
      const elapsed = performance.now() - refreshStartedAtRef.current;
      const waitMinMs = Math.max(0, PULL_MIN_DISPLAY_MS - elapsed);

      const complete = () => {
        if (!isMountedRef.current) {
          return;
        }
        if (!succeeded) {
          resetToIdle();
          return;
        }
        setFetchedCount(count);
        updatePhase("done");
        doneTimerRef.current = setTimeout(() => {
          if (isMountedRef.current) {
            resetToIdle();
          }
        }, PULL_DONE_HOLD_MS);
      };

      if (waitMinMs === 0) {
        complete();
      } else {
        minDisplayTimerRef.current = setTimeout(complete, waitMinMs);
      }
    },
    [resetToIdle, updatePhase],
  );

  const triggerRefresh = useCallback(() => {
    clearReleaseTimer();
    clearCompletionTimers();
    accumRef.current = 0;
    setFetchedCount(null);
    updateDistance(PULL_REST_HEIGHT);
    updatePhase("refreshing");
    refreshStartedAtRef.current = performance.now();
    playBreezeChimeSound();

    if (isSyncingRef.current) {
      reusingRunningSyncRef.current = true;
      return;
    }

    reusingRunningSyncRef.current = false;
    void Promise.resolve()
      .then(() => onRefreshRef.current())
      .then((result) => {
        if (result === false) {
          finishRefresh(null, false);
          return;
        }
        if (typeof result === "object" && result !== null) {
          if (!result.ok) {
            finishRefresh(null, false);
            return;
          }
          finishRefresh(
            typeof result.fetchedCount === "number" ? result.fetchedCount : null,
            true,
          );
          return;
        }
        finishRefresh(typeof result === "number" ? result : null, true);
      })
      .catch(() => {
        finishRefresh(null, false);
      });
  }, [
    clearCompletionTimers,
    clearReleaseTimer,
    finishRefresh,
    updateDistance,
    updatePhase,
  ]);

  const scheduleWheelRelease = useCallback(() => {
    clearReleaseTimer();
    releaseTimerRef.current = setTimeout(() => {
      releaseTimerRef.current = null;
      if (disabledRef.current) {
        resetToIdle();
        return;
      }
      if (phaseRef.current === "refreshing" || phaseRef.current === "done") {
        return;
      }
      if (pullDistanceRef.current >= PULL_TRIGGER_THRESHOLD) {
        triggerRefresh();
      } else {
        resetToIdle();
      }
    }, WHEEL_RELEASE_TIMEOUT_MS);
  }, [clearReleaseTimer, resetToIdle, triggerRefresh]);

  useEffect(() => {
    if (
      disabled &&
      (phaseRef.current === "pulling" || phaseRef.current === "ready")
    ) {
      clearReleaseTimer();
      touchActiveRef.current = false;
      resetToIdle();
    }
  }, [clearReleaseTimer, disabled, resetToIdle]);

  useEffect(() => {
    if (
      reusingRunningSyncRef.current &&
      phase === "refreshing" &&
      !isSyncing
    ) {
      reusingRunningSyncRef.current = false;
      finishRefresh(null, true);
    }
  }, [finishRefresh, isSyncing, phase]);

  useEffect(() => {
    isMountedRef.current = true;
    return () => {
      isMountedRef.current = false;
      clearReleaseTimer();
      clearCompletionTimers();
    };
  }, [clearCompletionTimers, clearReleaseTimer]);

  useEffect(() => {
    const container = scrollRef.current;
    if (!container) {
      return;
    }
    lastKnownScrollTopRef.current = container.scrollTop;

    const syncTopCooldown = () => {
      const currentTop = container.scrollTop;
      if (lastKnownScrollTopRef.current > 1 && currentTop <= 0.5) {
        lastReachedTopAtRef.current = performance.now();
      }
      lastKnownScrollTopRef.current = currentTop;
      return currentTop;
    };

    const handleScroll = () => {
      const currentTop = syncTopCooldown();
      if (
        currentTop > 0.5 &&
        (phaseRef.current === "pulling" || phaseRef.current === "ready")
      ) {
        clearReleaseTimer();
        resetToIdle();
      }
    };

    const handleWheel = (event: WheelEvent) => {
      if (
        disabledRef.current ||
        phaseRef.current === "refreshing" ||
        phaseRef.current === "done" ||
        event.ctrlKey ||
        event.metaKey ||
        Math.abs(event.deltaX) > Math.abs(event.deltaY)
      ) {
        return;
      }

      const currentTop = syncTopCooldown();
      if (currentTop > 0.5) {
        if (pullDistanceRef.current > 0) {
          clearReleaseTimer();
          resetToIdle();
        }
        return;
      }

      if (hasUnscrolledNestedScrollable(event.target, container)) {
        return;
      }

      const now = performance.now();
      if (event.deltaY < 0) {
        if (now - lastReachedTopAtRef.current < WHEEL_INERTIA_COOLDOWN_MS) {
          return;
        }
        accumRef.current = Math.min(480, accumRef.current + Math.abs(event.deltaY));
        const nextY = computePullDamping(accumRef.current, PULL_MAX_DISTANCE);
        updateDistance(nextY);
        updatePhase(nextY >= PULL_TRIGGER_THRESHOLD ? "ready" : "pulling");
        if (nextY > 1) {
          event.preventDefault();
        }
        scheduleWheelRelease();
        return;
      }

      if (event.deltaY > 0 && pullDistanceRef.current > 0) {
        accumRef.current = Math.max(0, accumRef.current - event.deltaY * 1.4);
        const nextY = computePullDamping(accumRef.current, PULL_MAX_DISTANCE);
        if (nextY <= 1) {
          clearReleaseTimer();
          resetToIdle();
        } else {
          updateDistance(nextY);
          updatePhase(nextY >= PULL_TRIGGER_THRESHOLD ? "ready" : "pulling");
          event.preventDefault();
          scheduleWheelRelease();
        }
      }
    };

    const handleTouchStart = (event: TouchEvent) => {
      if (
        disabledRef.current ||
        phaseRef.current === "refreshing" ||
        phaseRef.current === "done" ||
        event.touches.length !== 1
      ) {
        return;
      }
      const currentTop = syncTopCooldown();
      if (
        currentTop > 0.5 ||
        hasUnscrolledNestedScrollable(event.target, container)
      ) {
        touchActiveRef.current = false;
        return;
      }
      touchStartYRef.current = event.touches[0]?.clientY ?? 0;
      touchActiveRef.current = true;
    };

    const handleTouchMove = (event: TouchEvent) => {
      if (!touchActiveRef.current || event.touches.length !== 1) {
        return;
      }
      const currentTop = syncTopCooldown();
      if (currentTop > 0.5) {
        touchActiveRef.current = false;
        resetToIdle();
        return;
      }
      const deltaY = (event.touches[0]?.clientY ?? 0) - touchStartYRef.current;
      if (deltaY <= 0) {
        if (pullDistanceRef.current > 0) {
          resetToIdle();
        }
        return;
      }
      const nextY = computePullDamping(deltaY * 1.4, PULL_MAX_DISTANCE);
      updateDistance(nextY);
      updatePhase(nextY >= PULL_TRIGGER_THRESHOLD ? "ready" : "pulling");
      if (nextY > 1 && event.cancelable) {
        event.preventDefault();
      }
    };

    const handleTouchEnd = () => {
      if (!touchActiveRef.current) {
        return;
      }
      touchActiveRef.current = false;
      if (pullDistanceRef.current >= PULL_TRIGGER_THRESHOLD) {
        triggerRefresh();
      } else if (pullDistanceRef.current > 0) {
        resetToIdle();
      }
    };

    container.addEventListener("scroll", handleScroll, { passive: true });
    container.addEventListener("wheel", handleWheel, { passive: false });
    container.addEventListener("touchstart", handleTouchStart, { passive: true });
    container.addEventListener("touchmove", handleTouchMove, { passive: false });
    container.addEventListener("touchend", handleTouchEnd, { passive: true });
    container.addEventListener("touchcancel", handleTouchEnd, { passive: true });

    return () => {
      container.removeEventListener("scroll", handleScroll);
      container.removeEventListener("wheel", handleWheel);
      container.removeEventListener("touchstart", handleTouchStart);
      container.removeEventListener("touchmove", handleTouchMove);
      container.removeEventListener("touchend", handleTouchEnd);
      container.removeEventListener("touchcancel", handleTouchEnd);
    };
  }, [
    clearReleaseTimer,
    resetToIdle,
    scheduleWheelRelease,
    scrollRef,
    triggerRefresh,
    updateDistance,
    updatePhase,
  ]);

  return {
    phase,
    pullDistance,
    fetchedCount,
    reducedMotion,
  };
}
