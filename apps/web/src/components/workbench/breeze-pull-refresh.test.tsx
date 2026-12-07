import { useRef } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  resetBreezeChimeAudioForTest,
  setBreezePullSoundEnabled,
} from "@/lib/breeze-chime-sound";
import { BreezePullRefreshHeader } from "./breeze-pull-refresh";
import {
  PULL_DONE_HOLD_MS,
  PULL_MAX_DISTANCE,
  PULL_MIN_DISPLAY_MS,
  PULL_REST_HEIGHT,
  PULL_SYNC_SAFETY_TIMEOUT_MS,
  PULL_TRIGGER_THRESHOLD,
  WHEEL_INERTIA_COOLDOWN_MS,
  WHEEL_PULL_DEADZONE,
  WHEEL_RELEASE_TIMEOUT_MS,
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

    // Advance past 450ms cooldown and pull down beyond 48px deadzone.
    act(() => {
      vi.advanceTimersByTime(WHEEL_INERTIA_COOLDOWN_MS + 10);
    });
    const lightNudge = new WheelEvent("wheel", {
      deltaY: -36,
      bubbles: true,
      cancelable: true,
    });
    act(() => {
      container.dispatchEvent(lightNudge);
    });
    expect(lightNudge.defaultPrevented).toBe(false);
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );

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

  it("triggers refresh past 56px, holds 400ms min display, flashes count, and retracts in 220ms", async () => {
    const onRefresh = vi.fn().mockResolvedValue(3);
    render(<PullRefreshHarness onRefresh={onRefresh} />);

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    // Multiple negative deltas accumulate beyond 88px threshold (after 48px deadzone).
    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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

    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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
    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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
          deltaY: -120,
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

    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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
    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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

  it("renders v1 full-width breeze ribbon (360x36), compact 36x28 TuulikMark chime trio, and pull constants (44/88/112)", () => {
    expect(PULL_REST_HEIGHT).toBe(44);
    expect(PULL_TRIGGER_THRESHOLD).toBe(88);
    expect(PULL_MAX_DISTANCE).toBe(112);
    expect(WHEEL_PULL_DEADZONE).toBe(48);

    const { rerender } = render(
      <BreezePullRefreshHeader
        phase="pulling"
        pullDistance={28}
        fetchedCount={null}
        reducedMotion={false}
      />,
    );

    const header = screen.getByTestId("breeze-pull-refresh");
    expect(header.style.height).toBe("28px");
    expect(screen.getByText("轻拉微风同步")).toBeInTheDocument();

    const svgs = header.querySelectorAll("svg");
    expect(svgs).toHaveLength(2);

    const ribbonSvg = svgs[0]!;
    expect(ribbonSvg.getAttribute("viewBox")).toBe("0 0 360 36");
    expect(ribbonSvg.getAttribute("preserveAspectRatio")).toBe("none");

    const chimeSvg = svgs[1]!;
    expect(chimeSvg.getAttribute("viewBox")).toBe("0 0 36 28");
    const chimeGroups = chimeSvg.querySelectorAll("g");
    expect(chimeGroups).toHaveLength(3);
    expect(chimeGroups[0]?.style.transformOrigin).toBe("10px 3.5px");
    expect(chimeGroups[1]?.style.transformOrigin).toBe("18px 3.5px");
    expect(chimeGroups[2]?.style.transformOrigin).toBe("26px 3.5px");

    // Ready phase clamps height at PULL_MAX_DISTANCE (112px) and tilts chimes.
    rerender(
      <BreezePullRefreshHeader
        phase="ready"
        pullDistance={150}
        fetchedCount={null}
        reducedMotion={false}
      />,
    );
    expect(header.style.height).toBe("112px");
    expect(screen.getByText("松手同步")).toBeInTheDocument();
    expect(chimeGroups[0]?.style.transform).toBe("rotate(-6deg)");
    expect(chimeGroups[1]?.style.transform).toBe("rotate(5deg)");
    expect(chimeGroups[2]?.style.transform).toBe("rotate(-4deg)");

    // Refreshing phase rests at 44px and runs staggered sway animations.
    rerender(
      <BreezePullRefreshHeader
        phase="refreshing"
        pullDistance={PULL_REST_HEIGHT}
        fetchedCount={null}
        reducedMotion={false}
      />,
    );
    expect(header.style.height).toBe("44px");
    expect(screen.getByText("同步中...")).toBeInTheDocument();
    expect(chimeGroups[0]?.getAttribute("style") ?? "").toContain(
      "tuulik-chime-sway 1.15s ease-in-out 0ms infinite",
    );
    expect(chimeGroups[1]?.getAttribute("style") ?? "").toContain(
      "tuulik-chime-sway 1.15s ease-in-out 150ms infinite",
    );
    expect(chimeGroups[2]?.getAttribute("style") ?? "").toContain(
      "tuulik-chime-sway 1.15s ease-in-out 300ms infinite",
    );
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

    // Sub-threshold pull (< 56px) -> releases without triggering refresh or sound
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

    // Past-threshold pull (>= 88px) -> triggers refresh and plays wind-chime sound once
    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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

    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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

  it("holds refreshing phase until isSyncing transitions true -> false and resets on safety timeout", async () => {
    const onRefresh = vi.fn().mockResolvedValue(2);
    const { rerender } = render(
      <PullRefreshHarness isSyncing={false} onRefresh={onRefresh} />,
    );

    const container = screen.getByTestId("scroll-container");
    setScrollMetrics(container, {
      scrollTop: 0,
      scrollHeight: 800,
      clientHeight: 200,
    });

    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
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

    // Sync enters active state -> stays refreshing even past PULL_MIN_DISPLAY_MS
    rerender(<PullRefreshHarness isSyncing={true} onRefresh={onRefresh} />);
    await act(async () => {
      vi.advanceTimersByTime(PULL_MIN_DISPLAY_MS + 100);
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "refreshing",
    );

    // Transition true -> false finishes cleanly to done (+2 封) then idle
    rerender(<PullRefreshHarness isSyncing={false} onRefresh={onRefresh} />);
    await act(async () => {
      await Promise.resolve();
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "done",
    );
    expect(screen.getByText("+2 封")).toBeInTheDocument();

    await act(async () => {
      vi.advanceTimersByTime(PULL_DONE_HOLD_MS + 20);
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );

    // Safety timeout fallback resets stuck refreshing state cleanly to idle even if isSyncing stays true
    for (let i = 0; i < 6; i += 1) {
      act(() => {
        container.dispatchEvent(
          new WheelEvent("wheel", {
            deltaY: -130,
            bubbles: true,
            cancelable: true,
          }),
        );
      });
    }
    await act(async () => {
      vi.advanceTimersByTime(WHEEL_RELEASE_TIMEOUT_MS);
    });
    rerender(<PullRefreshHarness isSyncing={true} onRefresh={onRefresh} />);

    await act(async () => {
      vi.advanceTimersByTime(PULL_SYNC_SAFETY_TIMEOUT_MS + 50);
    });
    expect(screen.getByTestId("breeze-pull-refresh")).toHaveAttribute(
      "data-phase",
      "idle",
    );
  });
});
