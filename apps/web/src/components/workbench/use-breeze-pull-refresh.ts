import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { playBreezeChimeSound } from "@/lib/breeze-chime-sound";
import { isNumber } from "@/lib/utils";

export const PULL_REST_HEIGHT = 44;
export const PULL_TRIGGER_THRESHOLD = 88;
export const PULL_MAX_DISTANCE = 112;
export const PULL_MIN_DISPLAY_MS = 400;
export const PULL_DONE_HOLD_MS = 220;
export const PULL_SYNC_SAFETY_TIMEOUT_MS = 1500;
export const WHEEL_INERTIA_COOLDOWN_MS = 450;
export const WHEEL_RELEASE_TIMEOUT_MS = 140;
export const WHEEL_PULL_DEADZONE = 48;

export type BreezePullPhase = "idle" | "pulling" | "ready" | "refreshing" | "done";

function computePullDamping(accum: number, maxPull: number = PULL_MAX_DISTANCE): number {
  if (accum <= 0 || maxPull <= 0) {
    return 0;
  }

  return maxPull * (1 - Math.exp(-(accum * 0.28) / maxPull));
}

function hasUnscrolledNestedScrollable(
  target: EventTarget | null,
  container: HTMLElement,
): boolean {
  let current: HTMLElement | null =
    target instanceof HTMLElement ? target : target instanceof Node ? target.parentElement : null;

  while (current && current !== container) {
    const style = window.getComputedStyle(current);
    const overflowY = style.overflowY;
    const isScrollableY = overflowY === "auto" || overflowY === "scroll" || overflowY === "overlay";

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

function usePrefersReducedMotion(): boolean {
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

    const maybeModernMq: {
      addEventListener?: MediaQueryList["addEventListener"];
    } = mq;

    if (maybeModernMq.addEventListener !== undefined) {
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
  const safetyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refreshStartedAtRef = useRef(0);
  const reusingRunningSyncRef = useRef(false);
  const pendingCompletionRef = useRef<{ count: number | null } | null>(null);
  const minDisplayPendingCountRef = useRef<number | null>(null);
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

    if (safetyTimerRef.current !== null) {
      clearTimeout(safetyTimerRef.current);
      safetyTimerRef.current = null;
    }
  }, []);

  const resetToIdle = useCallback(() => {
    clearCompletionTimers();
    accumRef.current = 0;
    reusingRunningSyncRef.current = false;
    pendingCompletionRef.current = null;
    updateDistance(0);
    updatePhase("idle");
    setFetchedCount(null);
  }, [clearCompletionTimers, updateDistance, updatePhase]);

  const armSafetyFallbackTimer = useCallback(() => {
    if (safetyTimerRef.current !== null) {
      clearTimeout(safetyTimerRef.current);
    }

    safetyTimerRef.current = setTimeout(() => {
      safetyTimerRef.current = null;

      if (isMountedRef.current && phaseRef.current === "refreshing") {
        resetToIdle();
      }
    }, PULL_SYNC_SAFETY_TIMEOUT_MS);
  }, [resetToIdle]);

  const finishRefresh = useCallback(
    (count: number | null, succeeded: boolean) => {
      if (!isMountedRef.current) {
        return;
      }

      const elapsed = performance.now() - refreshStartedAtRef.current;
      const waitMinMs = Math.max(0, PULL_MIN_DISPLAY_MS - elapsed);

      const complete = () => {
        minDisplayPendingCountRef.current = null;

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
        minDisplayPendingCountRef.current = succeeded ? count : null;
        minDisplayTimerRef.current = setTimeout(complete, waitMinMs);
      }
    },
    [resetToIdle, updatePhase],
  );

  const triggerRefresh = useCallback(() => {
    clearReleaseTimer();
    clearCompletionTimers();
    accumRef.current = 0;
    pendingCompletionRef.current = null;
    setFetchedCount(null);
    updateDistance(PULL_REST_HEIGHT);
    updatePhase("refreshing");
    refreshStartedAtRef.current = performance.now();
    playBreezeChimeSound();

    if (isSyncingRef.current) {
      reusingRunningSyncRef.current = true;
      armSafetyFallbackTimer();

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

        let nextCount: number | null = null;

        if (isNumber(result)) {
          nextCount = result;
        } else if (result !== true && result !== undefined) {
          if (!result.ok) {
            finishRefresh(null, false);

            return;
          }

          nextCount = isNumber(result.fetchedCount) ? result.fetchedCount : null;
        }

        if (isSyncingRef.current) {
          pendingCompletionRef.current = { count: nextCount };
          armSafetyFallbackTimer();

          return;
        }

        finishRefresh(nextCount, true);
      })
      .catch(() => {
        finishRefresh(null, false);
      });
  }, [
    armSafetyFallbackTimer,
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
    if (disabled && (phaseRef.current === "pulling" || phaseRef.current === "ready")) {
      clearReleaseTimer();
      touchActiveRef.current = false;
      resetToIdle();
    }
  }, [clearReleaseTimer, disabled, resetToIdle]);

  useEffect(() => {
    if (phase !== "refreshing") {
      return;
    }

    if (isSyncing) {
      if (minDisplayTimerRef.current !== null) {
        clearTimeout(minDisplayTimerRef.current);
        minDisplayTimerRef.current = null;

        if (pendingCompletionRef.current === null) {
          pendingCompletionRef.current = {
            count: minDisplayPendingCountRef.current,
          };
        }

        minDisplayPendingCountRef.current = null;
        reusingRunningSyncRef.current = true;
        armSafetyFallbackTimer();
      } else if (
        (reusingRunningSyncRef.current || pendingCompletionRef.current !== null) &&
        safetyTimerRef.current === null
      ) {
        armSafetyFallbackTimer();
      }

      return;
    }

    if (reusingRunningSyncRef.current || pendingCompletionRef.current !== null) {
      if (safetyTimerRef.current !== null) {
        clearTimeout(safetyTimerRef.current);
        safetyTimerRef.current = null;
      }

      const pendingCount = pendingCompletionRef.current?.count ?? null;
      reusingRunningSyncRef.current = false;
      pendingCompletionRef.current = null;
      finishRefresh(pendingCount, true);
    }
  }, [armSafetyFallbackTimer, finishRefresh, isSyncing, phase]);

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

      if (currentTop > 0.5 && (phaseRef.current === "pulling" || phaseRef.current === "ready")) {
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

        accumRef.current = Math.min(960, accumRef.current + Math.abs(event.deltaY));
        const effectiveAccum = Math.max(0, accumRef.current - WHEEL_PULL_DEADZONE);
        const nextY = computePullDamping(effectiveAccum, PULL_MAX_DISTANCE);
        updateDistance(nextY);

        if (nextY <= 1) {
          updatePhase("idle");
        } else {
          updatePhase(nextY >= PULL_TRIGGER_THRESHOLD ? "ready" : "pulling");
          event.preventDefault();
        }

        scheduleWheelRelease();

        return;
      }

      if (event.deltaY > 0 && (pullDistanceRef.current > 0 || accumRef.current > 0)) {
        accumRef.current = Math.max(0, accumRef.current - event.deltaY * 1.4);
        const effectiveAccum = Math.max(0, accumRef.current - WHEEL_PULL_DEADZONE);
        const nextY = computePullDamping(effectiveAccum, PULL_MAX_DISTANCE);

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

      if (currentTop > 0.5 || hasUnscrolledNestedScrollable(event.target, container)) {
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
