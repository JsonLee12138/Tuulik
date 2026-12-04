import { useRef } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  resetBreezeChimeAudioForTest,
  setBreezePullSoundEnabled,
} from "@/lib/breeze-chime-sound";
import { BreezePullRefreshHeader } from "./breeze-pull-refresh";
import {
  CHIME_CENTER_OFFSETS_PX,
  DEFAULT_CHIME_STAGE_WIDTH,
  PULL_DONE_HOLD_MS,
  PULL_MAX_DISTANCE,
  PULL_MIN_DISPLAY_MS,
  PULL_REST_HEIGHT,
  PULL_TRIGGER_THRESHOLD,
  WHEEL_INERTIA_COOLDOWN_MS,
  WHEEL_RELEASE_TIMEOUT_MS,
  computeChimeCurveParams,
  computeWindChimeGeometry,
  evaluateQuadraticBezier,
  type BreezePullPhase,
  type BreezePullRefreshResult,
  useBreezePullRefresh,
} from "./use-breeze-pull-refresh";

interface HarnessProps {
  isSyncing?: boolean;
  disabled?: boolean;
  onRefresh?: () => Promise<BreezePullRefreshResult> | BreezePullRefreshResult;
}

function PullRefreshHarness({
  isSyncing = false,
  disabled = false,
  onRefresh = vi.fn(),
}: HarnessProps) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const { phase, pullDistance, fetchedCount, reducedMotion } =
    useBreezePullRefresh({
      scrollRef,
      isSyncing,
      disabled,
      onRefresh,
    });

  return (
    <div>
      <BreezePullRefreshHeader
        phase={phase}
        pullDistance={pullDistance}
        fetchedCount={fetchedCount}
        reducedMotion={reducedMotion}
      />
      <div
        ref={scrollRef}
        data-testid="scroll-container"
        style={{ height: 200, overflowY: "auto" }}
      >
        <div
          data-testid="nested-scrollable"
          style={{ height: 100, overflowY: "auto" }}
        >
          <div style={{ height: 400 }}>nested content</div>
        </div>
        <div style={{ height: 600 }}>list content</div>
      </div>
    </div>
  );
}

function setScrollMetrics(
  el: HTMLElement,
  metrics: { scrollTop?: number; scrollHeight?: number; clientHeight?: number },
) {
  if (metrics.scrollTop !== undefined) {
    Object.defineProperty(el, "scrollTop", {
      value: metrics.scrollTop,
      writable: true,
      configurable: true,
    });
  }
  if (metrics.scrollHeight !== undefined) {
    Object.defineProperty(el, "scrollHeight", {
      value: metrics.scrollHeight,
      configurable: true,
    });
  }
  if (metrics.clientHeight !== undefined) {
    Object.defineProperty(el, "clientHeight", {
      value: metrics.clientHeight,
      configurable: true,
    });
  }
}

function mockReducedMotion(matches: boolean) {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    configurable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)" ? matches : false,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
}

function parseQuadraticPath(d: string) {
  const match =
    /^M\s*([+-]?\d*\.?\d+)\s+([+-]?\d*\.?\d+)\s+Q\s*([+-]?\d*\.?\d+)\s+([+-]?\d*\.?\d+),?\s+([+-]?\d*\.?\d+)\s+([+-]?\d*\.?\d+)$/.exec(
      d.trim(),
    );
  if (!match) {
    throw new Error(`Unexpected quadratic Bezier path: ${d}`);
  }
  return {
    p0: { x: Number(match[1]), y: Number(match[2]) },
    p1: { x: Number(match[3]), y: Number(match[4]) },
    p2: { x: Number(match[5]), y: Number(match[6]) },
  };
}

describe("BreezePullRefresh (SVG D1 + desktop wheel gesture)", () => {
  const originalAudioContext = (window as unknown as { AudioContext?: unknown })
    .AudioContext;

  beforeEach(() => {
    vi.useFakeTimers();
    mockReducedMotion(false);
    window.localStorage.clear();
    resetBreezeChimeAudioForTest();
  });

  afterEach(() => {
    vi.useRealTimers();
    mockReducedMotion(true);
    if (originalAudioContext === undefined) {
      delete (window as unknown as { AudioContext?: unknown }).AudioContext;
    } else {
      (window as unknown as { AudioContext?: unknown }).AudioContext =
        originalAudioContext;
    }
  });

  it("enforces 180ms top-edge inertia cooldown before engaging wheel pull", () => {
    const onRefresh = vi.fn();
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 120,
      scrollHeight: 800,
      clientHeight: 200,
    });
    fireEvent.scroll(container);

    // Return to top -> starts 180ms cooldown.
    setScrollMetrics(container, { scrollTop: 0 });
    fireEvent.scroll(container);

    const inertiaWheel = new WheelEvent("wheel", {
      deltaY: -120,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      container.dispatchEvent(inertiaWheel);
    });
    expect(inertiaWheel.defaultPrevented).toBe(false);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );

    // Advance past 180ms cooldown and pull down.
    act(() => {
      vi.advanceTimersByTime(WHEEL_INERTIA_COOLDOWN_MS + 10);
    });
    const activeWheel = new WheelEvent("wheel", {
      deltaY: -120,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      container.dispatchEvent(activeWheel);
    });
    expect(activeWheel.defaultPrevented).toBe(true);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "pulling",
    );
    expect(onRefresh).not.toHaveBeenCalled();
  });

  it("triggers refresh past 64px, holds 400ms min display, flashes count, and retracts in 220ms", async () => {
    const onRefresh = vi.fn().mockResolvedValue(3);
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    // Multiple negative deltas accumulate beyond 56px threshold.
    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -80,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }

    const header = screen.getByTestId("breeze-pull-refresh");
    expect(header).toHaveAttribute("data-phase", "ready");
    expect(parseFloat(header.style.height)).toBeGreaterThanOrEqual(
      PULL_TRIGGER_THRESHOLD,
    );
    expect(screen.getByText("松手同步")).toBeInTheDocument();

    // Release after 140ms of wheel inactivity.
    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    expect(onRefresh).toHaveBeenCalledTimes(1);
    expect(header).toHaveAttribute("data-phase", "refreshing");
    expect(header.style.height).toBe(`${PULL_REST_HEIGHT}px`);
    expect(screen.getByText("同步中...")).toBeInTheDocument();

    // Still holds minimum 400ms display before transitioning to done.
    await act(async () => {
      vi.advanceTimersByTime(PULL_MIN_DISPLAY_MS);
    });
    expect(header).toHaveAttribute("data-phase", "done");
    expect(screen.getByText("+3 封")).toBeInTheDocument();

    // Retracts after 220ms.
    act(() => {
      vi.advanceTimersByTime(PULL_DONE_HOLD_MS);
    });
    expect(header).toHaveAttribute("data-phase", "idle");
    expect(header.style.height).toBe("0px");
  });

  it("reuses active isSyncing without firing duplicate onRefresh calls", async () => {
    const onRefresh = vi.fn();
    const { rerender } = render(
      <PullRefreshHarness isSyncing={true} onRefresh={onRefresh} />,
    );

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }

    act(() => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    expect(onRefresh).not.toHaveBeenCalled();
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "refreshing",
    );

    act(() => {
      vi.advanceTimersByTime(PULL_MIN_DISPLAY_MS);
    });
    rerender(<PullRefreshHarness isSyncing={false} onRefresh={onRefresh} />);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "done",
    );
    expect(screen.getByText("已更新")).toBeInTheDocument();
  });

  it("does not intercept wheel events inside an unscrolled-to-top nested scrollable element or hijack mouse drag", () => {
    const onRefresh = vi.fn();
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    const nested = screen.getByTestId("nested-scrollable");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });
    setScrollMetrics(nested, {
      scrollTop: 40,
      scrollHeight: 400,
      clientHeight: 100,
    });

    const nestedWheel = new WheelEvent("wheel", {
      deltaY: -120,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      nested.dispatchEvent(nestedWheel);
    });
    expect(nestedWheel.defaultPrevented).toBe(false);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );

    // Left mouse button drag never activates pull.
    fireEvent.mouseDown(container, { clientY: 10, button: 0 });
    fireEvent.mouseMove(container, { clientY: 160, button: 0 });
    fireEvent.mouseUp(container, { clientY: 160, button: 0 });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );
    expect(onRefresh).not.toHaveBeenCalled();
  });

  it("respects prefers-reduced-motion and disables continuous sway animations", () => {
    mockReducedMotion(true);
    const onRefresh = vi.fn().mockResolvedValue(0);
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const header = screen.getByTestId("breeze-pull-refresh");
    expect(header).toHaveAttribute("data-reduced-motion", "true");
    expect(header.style.transition).toBe("none");

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });
    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }
    act(() => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    const animatedGroup = header.querySelector("svg g");
    expect(animatedGroup?.getAttribute("style") ?? "").not.toContain(
      "tuulik-chime-sway",
    );
  });

  it("retracts smoothly on reverse scroll without triggering refresh", () => {
    const onRefresh = vi.fn();
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    act(() => {
      container.dispatchEvent(
        new WheelEvent("wheel", {
          deltaY: -80,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "pulling",
    );

    act(() => {
      container.dispatchEvent(
        new WheelEvent("wheel", {
          deltaY: 120,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );
    expect(onRefresh).not.toHaveBeenCalled();
  });

  it("retracts cleanly to idle without flashing done when sync returns { ok: false }", async () => {
    const onRefresh = vi.fn().mockResolvedValue({ ok: false });
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }

    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    expect(onRefresh).toHaveBeenCalledTimes(1);

    await act(async () => {
      vi.advanceTimersByTime(PULL_MIN_DISPLAY_MS);
    });
    const header = screen.getByTestId("breeze-pull-refresh");
    expect(header).toHaveAttribute("data-phase", "idle");
    expect(screen.queryByText("已更新")).not.toBeInTheDocument();
  });

  it("ignores pinch-zoom (ctrlKey/metaKey), horizontal-dominant wheel, and cancels pending release when disabled", () => {
    const onRefresh = vi.fn();
    const { rerender } = render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    const zoomWheel = new WheelEvent("wheel", {
      deltaY: -120,
      ctrlKey: true,
      bubbles: true,
      cancelable: true,
    });
    const horizontalWheel = new WheelEvent("wheel", {
      deltaX: 120,
      deltaY: -40,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      container.dispatchEvent(zoomWheel);
      container.dispatchEvent(horizontalWheel);
    });
    expect(zoomWheel.defaultPrevented).toBe(false);
    expect(horizontalWheel.defaultPrevented).toBe(false);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );

    // Pull past threshold then disable before 140ms release timeout fires.
    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "ready",
    );

    rerender(<PullRefreshHarness disabled={true} onRefresh={onRefresh} />);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );
    act(() => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS + 20);
    });
    expect(onRefresh).not.toHaveBeenCalled();
  });

  it("strictly attaches every wind-chime top anchor and transformOrigin to exact quadratic Bezier B(t) across widths (320px/360px/420px), pullDistances, and phases (< 0.01px error)", () => {
    const originalResizeObserver = globalThis.ResizeObserver;
    const observers: Array<{
      callback: ResizeObserverCallback;
      target: Element | null;
    }> = [];

    class MockResizeObserver {
      private readonly callback: ResizeObserverCallback;
      constructor(callback: ResizeObserverCallback) {
        this.callback = callback;
        observers.push({ callback, target: null });
      }
      observe(target: Element) {
        const entry = observers.find((item) => item.callback === this.callback);
        if (entry) {
          entry.target = target;
        }
      }
      unobserve() {}
      disconnect() {}
    }

    globalThis.ResizeObserver =
      MockResizeObserver as unknown as typeof ResizeObserver;

    try {
      const cases: Array<{
        phase: BreezePullPhase;
        pullDistance: number;
        reducedMotion: boolean;
      }> = [
        { phase: "idle", pullDistance: 0, reducedMotion: false },
        { phase: "pulling", pullDistance: 12, reducedMotion: false },
        { phase: "pulling", pullDistance: 36, reducedMotion: false },
        { phase: "ready", pullDistance: PULL_TRIGGER_THRESHOLD, reducedMotion: false },
        { phase: "ready", pullDistance: PULL_MAX_DISTANCE, reducedMotion: false },
        { phase: "refreshing", pullDistance: PULL_REST_HEIGHT, reducedMotion: false },
        { phase: "done", pullDistance: PULL_REST_HEIGHT, reducedMotion: false },
        { phase: "pulling", pullDistance: 40, reducedMotion: true },
        { phase: "ready", pullDistance: PULL_TRIGGER_THRESHOLD, reducedMotion: true },
        { phase: "refreshing", pullDistance: PULL_REST_HEIGHT, reducedMotion: true },
      ];

      const { rerender } = render(
        <BreezePullRefreshHeader
          phase="idle"
          pullDistance={0}
          fetchedCount={null}
          reducedMotion={false}
        />,
      );

      const widthCases = [DEFAULT_CHIME_STAGE_WIDTH, 320, 420];
      for (const stageWidth of widthCases) {
        if (stageWidth !== DEFAULT_CHIME_STAGE_WIDTH) {
          act(() => {
            for (const observer of observers) {
              if (observer.target) {
                observer.callback(
                  [
                    {
                      target: observer.target,
                      contentRect: {
                        width: stageWidth,
                        height: PULL_REST_HEIGHT,
                        top: 0,
                        left: 0,
                        bottom: PULL_REST_HEIGHT,
                        right: stageWidth,
                        x: 0,
                        y: 0,
                        toJSON: () => ({}),
                      },
                    } as ResizeObserverEntry,
                  ],
                  {} as ResizeObserver,
                );
              }
            }
          });
        }

        const expectedParams = computeChimeCurveParams(stageWidth);

        for (const testCase of cases) {
          rerender(
            <BreezePullRefreshHeader
              phase={testCase.phase}
              pullDistance={testCase.pullDistance}
              fetchedCount={testCase.phase === "done" ? 2 : null}
              reducedMotion={testCase.reducedMotion}
            />,
          );

          const header = screen.getByTestId("breeze-pull-refresh");
          const svgs = header.querySelectorAll("svg");
          expect(svgs).toHaveLength(1);
          const svg = screen.getByTestId("breeze-chime-svg");
          expect(svg.getAttribute("preserveAspectRatio")).not.toBe("none");

          const viewBoxParts = (svg.getAttribute("viewBox") ?? "")
            .trim()
            .split(/\s+/)
            .map(Number);
          expect(viewBoxParts[0]).toBe(0);
          expect(viewBoxParts[1]).toBe(0);
          expect(viewBoxParts[2]).toBe(stageWidth);
          const svgHeight = viewBoxParts[3] ?? 0;
          expect(svgHeight).toBeGreaterThanOrEqual(PULL_REST_HEIGHT);

          const rope = screen.getByTestId("breeze-chime-rope");
          const ropeD = rope.getAttribute("d") ?? "";
          const curve = parseQuadraticPath(ropeD);
          expect(curve.p0.x).toBe(0);
          expect(curve.p0.y).toBe(2);
          expect(curve.p1.x).toBe(stageWidth / 2);
          expect(curve.p2.x).toBe(stageWidth);
          expect(curve.p2.y).toBe(2);

          const wash = screen.getByTestId("breeze-chime-wash");
          expect(wash.getAttribute("d")).toBe(
            `${ropeD} L ${stageWidth} 0 L 0 0 Z`,
          );

          const anchorXs: number[] = [];
          expectedParams.forEach((t, index) => {
            const expectedAnchor = evaluateQuadraticBezier(curve, t);
            const line = screen.getByTestId(`breeze-chime-string-${index}`);
            const knot = screen.getByTestId(`breeze-chime-knot-${index}`);
            const tube = screen.getByTestId(`breeze-chime-tube-${index}`);
            const tail = screen.getByTestId(`breeze-chime-tail-${index}`);
            const bob = screen.getByTestId(`breeze-chime-bob-${index}`);
            const group = line.closest("g");
            expect(group).not.toBeNull();

            const x1 = Number(line.getAttribute("x1"));
            const y1 = Number(line.getAttribute("y1"));
            const cx = Number(knot.getAttribute("cx"));
            const cy = Number(knot.getAttribute("cy"));
            anchorXs.push(cx);

            expect(Math.abs(x1 - expectedAnchor.x)).toBeLessThan(0.01);
            expect(Math.abs(y1 - expectedAnchor.y)).toBeLessThan(0.01);
            expect(Math.abs(cx - expectedAnchor.x)).toBeLessThan(0.01);
            expect(Math.abs(cy - expectedAnchor.y)).toBeLessThan(0.01);

            const origin = group?.style.transformOrigin ?? "";
            const originMatch = /^([+-]?\d*\.?\d+)px\s+([+-]?\d*\.?\d+)px$/.exec(
              origin.trim(),
            );
            expect(originMatch).not.toBeNull();
            expect(
              Math.abs(Number(originMatch![1]) - expectedAnchor.x),
            ).toBeLessThan(0.01);
            expect(
              Math.abs(Number(originMatch![2]) - expectedAnchor.y),
            ).toBeLessThan(0.01);

            // Slender capsule tube silhouette (2.2-2.6px wide, 11-18px tall)
            const tubeWidth = Number(tube.getAttribute("width"));
            const tubeHeight = Number(tube.getAttribute("height"));
            const tubeRx = Number(tube.getAttribute("rx"));
            expect(tubeWidth).toBeGreaterThanOrEqual(2.2);
            expect(tubeWidth).toBeLessThanOrEqual(2.6);
            expect(tubeHeight).toBeGreaterThanOrEqual(11);
            expect(tubeHeight).toBeLessThanOrEqual(18);
            expect(Math.abs(tubeRx - tubeWidth / 2)).toBeLessThan(0.01);

            // Total ornament drop is elongated and never clipped by svgHeight
            const tailEndY = Number(tail.getAttribute("y2"));
            const bobY = Number(bob.getAttribute("cy"));
            expect(bobY).toBeLessThan(tailEndY);
            expect(tailEndY).toBeLessThanOrEqual(svgHeight);
            if (
              testCase.phase === "ready" ||
              testCase.phase === "refreshing" ||
              testCase.phase === "done"
            ) {
              expect(tailEndY).toBeLessThanOrEqual(
                parseFloat(header.style.height),
              );
            }
          });

          // Tight central clustering [-16, 0, +16] around width/2
          CHIME_CENTER_OFFSETS_PX.forEach((dx, index) => {
            expect(Math.abs(anchorXs[index]! - (stageWidth / 2 + dx))).toBeLessThan(
              0.01,
            );
          });
          expect(anchorXs[2]! - anchorXs[0]!).toBeCloseTo(32, 2);

          // Status label stays offset to the right of the chime cluster
          const status = screen.getByTestId("breeze-pull-status");
          expect(parseFloat(status.style.left)).toBeGreaterThan(
            anchorXs[2]! + 8,
          );
        }
      }

      // Direct geometry check for drop ranges: left ~22-29, center ~29-38, right ~25-33
      const idleGeom = computeWindChimeGeometry("idle", 0, false, 360);
      const readyGeom = computeWindChimeGeometry(
        "ready",
        PULL_TRIGGER_THRESHOLD,
        false,
        360,
      );
      expect(idleGeom.chimes[0]!.totalDrop).toBeCloseTo(22, 1);
      expect(readyGeom.chimes[0]!.totalDrop).toBeCloseTo(29, 1);
      expect(idleGeom.chimes[1]!.totalDrop).toBeCloseTo(29, 1);
      expect(readyGeom.chimes[1]!.totalDrop).toBeCloseTo(38, 1);
      expect(idleGeom.chimes[2]!.totalDrop).toBeCloseTo(25, 1);
      expect(readyGeom.chimes[2]!.totalDrop).toBeCloseTo(33, 1);
    } finally {
      globalThis.ResizeObserver = originalResizeObserver;
    }
  });

  it("plays wind-chime audio only when pull refresh actually triggers, and respects disabled preference without constructing AudioContext", async () => {
    const startSpy = vi.fn();
    const audioCtorSpy = vi.fn().mockImplementation(function MockAudioCtx() {
      return {
        currentTime: 0,
        state: "running",
        destination: {},
        createOscillator: () => ({
          type: "sine",
          frequency: { setValueAtTime: vi.fn() },
          connect: vi.fn(),
          start: startSpy,
          stop: vi.fn(),
        }),
        createGain: () => ({
          gain: {
            setValueAtTime: vi.fn(),
            exponentialRampToValueAtTime: vi.fn(),
          },
          connect: vi.fn(),
        }),
      };
    });
    (window as unknown as { AudioContext: unknown }).AudioContext = audioCtorSpy;

    const onRefresh = vi.fn().mockResolvedValue(1);
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    // Sub-threshold pull (< 64px) -> releases without triggering refresh or sound
    act(() => {
      container.dispatchEvent(
        new WheelEvent("wheel", {
          deltaY: -40,
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS + 20);
    });
    expect(onRefresh).not.toHaveBeenCalled();
    expect(audioCtorSpy).not.toHaveBeenCalled();
    expect(startSpy).not.toHaveBeenCalled();

    // Past-threshold pull (>= 64px) -> triggers refresh and plays wind-chime sound once
    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }
    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    expect(onRefresh).toHaveBeenCalledTimes(1);
    expect(audioCtorSpy).toHaveBeenCalledTimes(1);
    expect(startSpy).toHaveBeenCalled();

    // Finish refresh cycle
    await act(async () => {
      vi.advanceTimersByTime(PULL_MIN_DISPLAY_MS + PULL_DONE_HOLD_MS + 50);
    });

    // Disable sound preference -> next pull refresh must NOT construct AudioContext or play sound
    audioCtorSpy.mockClear();
    startSpy.mockClear();
    resetBreezeChimeAudioForTest();
    setBreezePullSoundEnabled(false);

    for (let i = 0; i < 4; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -90,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }
    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    expect(onRefresh).toHaveBeenCalledTimes(2);
    expect(audioCtorSpy).not.toHaveBeenCalled();
    expect(startSpy).not.toHaveBeenCalled();
  });
});
