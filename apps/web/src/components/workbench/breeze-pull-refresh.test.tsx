import { useRef } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { BreezePullRefreshHeader } from "./breeze-pull-refresh";
import {
  PULL_DONE_HOLD_MS,
  PULL_MIN_DISPLAY_MS,
  PULL_REST_HEIGHT,
  PULL_TRIGGER_THRESHOLD,
  WHEEL_INERTIA_COOLDOWN_MS,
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
  beforeEach(() => {
    vi.useFakeTimers();
    mockReducedMotion(false);
  });

  afterEach(() => {
    vi.useRealTimers();
    mockReducedMotion(true);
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

  it("triggers refresh past 56px, holds 400ms min display, flashes count, and retracts in 220ms", async () => {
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
});
