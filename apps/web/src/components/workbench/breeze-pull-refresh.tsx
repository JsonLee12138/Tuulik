import { useEffect, useId, useRef, useState } from "react";
import { cn } from "@/lib/utils";
import {
  DEFAULT_CHIME_STAGE_WIDTH,
  computeWindChimeGeometry,
  type BreezePullPhase,
} from "./use-breeze-pull-refresh";

export interface BreezePullRefreshHeaderProps {
  phase: BreezePullPhase;
  pullDistance: number;
  fetchedCount: number | null;
  reducedMotion: boolean;
}

export function BreezePullRefreshHeader({
  phase,
  pullDistance,
  fetchedCount,
  reducedMotion,
}: BreezePullRefreshHeaderProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const gradientId = useId();
  const [stageWidth, setStageWidth] = useState<number>(DEFAULT_CHIME_STAGE_WIDTH);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) {
      return;
    }

    const updateMeasuredWidth = (candidate?: number) => {
      const raw =
        candidate && candidate > 0
          ? candidate
          : el.getBoundingClientRect().width || el.clientWidth;
      if (Number.isFinite(raw) && raw > 0) {
        const normalized = Math.round(raw * 100) / 100;
        setStageWidth((prev) =>
          Math.abs(prev - normalized) > 0.05 ? normalized : prev,
        );
      }
    };

    updateMeasuredWidth();

    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const ro = new ResizeObserver((entries) => {
      const entry = entries[0];
      updateMeasuredWidth(entry?.contentRect.width);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const isVisible = phase !== "idle" || pullDistance > 0.5;
  const geometry = computeWindChimeGeometry(
    phase,
    pullDistance,
    reducedMotion,
    stageWidth,
  );
  const { width, svgHeight, height, progress, ropePath, washPath, chimes } =
    geometry;

  const statusLabel =
    phase === "done"
      ? fetchedCount && fetchedCount > 0
        ? `+${fetchedCount} 封`
        : "已更新"
      : phase === "refreshing"
        ? "同步中..."
        : phase === "ready"
          ? "松手同步"
          : "轻拉微风同步";

  const isAnimated =
    !reducedMotion && (phase === "refreshing" || phase === "ready");
  const statusLeft = Math.round(width / 2) + 28;
  const statusTop = Math.max(10, Math.round(height - 24));

  return (
    <div
      ref={containerRef}
      data-testid="breeze-pull-refresh"
      data-phase={phase}
      data-reduced-motion={reducedMotion ? "true" : "false"}
      data-stage-width={width}
      style={{
        height: `${height}px`,
        transition:
          phase === "pulling" || phase === "ready" || reducedMotion
            ? "none"
            : "height 220ms cubic-bezier(0.22, 1, 0.36, 1)",
      }}
      className={cn(
        "relative w-full shrink-0 select-none overflow-hidden border-border/50 bg-background/85 text-foreground",
        isVisible ? "border-b opacity-100" : "border-b-0 opacity-0",
      )}
    >
      {/* Single full-width 1:1 SVG: seamless breeze wash + edge-to-edge Bezier rope + central chime ornaments */}
      <svg
        data-testid="breeze-chime-svg"
        viewBox={`0 0 ${width} ${svgHeight}`}
        aria-hidden="true"
        style={{ height: `${svgHeight}px` }}
        className="pointer-events-none block w-full shrink-0 text-foreground/85"
      >
        <defs>
          <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
            <stop
              offset="0%"
              stopColor="var(--primary)"
              stopOpacity={0.08 + 0.08 * progress}
            />
            <stop
              offset="100%"
              stopColor="var(--primary)"
              stopOpacity={0.015}
            />
          </linearGradient>
        </defs>

        <path
          data-testid="breeze-chime-wash"
          d={washPath}
          fill={`url(#${gradientId})`}
        />

        <path
          data-testid="breeze-chime-rope"
          d={ropePath}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.35"
          strokeLinecap="round"
        />

        {chimes.map((chime, index) => {
          const tubeY = chime.anchor.y + chime.upperStringLength;
          const tubeBottomY = tubeY + chime.tubeHeight;
          const bobCenterY = tubeBottomY + chime.lowerStringLength;
          const tailEndY = bobCenterY + chime.tailLength;

          return (
            <g
              key={chime.id}
              data-chime-index={index}
              style={{
                transformBox: "view-box",
                transformOrigin: `${chime.anchor.x}px ${chime.anchor.y}px`,
                transform:
                  phase === "ready" && !reducedMotion
                    ? `rotate(${chime.readyAngleDeg}deg)`
                    : undefined,
                animation:
                  isAnimated && phase === "refreshing"
                    ? `tuulik-chime-sway 1.15s ease-in-out ${chime.swayDelayMs}ms infinite`
                    : undefined,
              }}
            >
              <circle
                data-testid={`breeze-chime-knot-${index}`}
                cx={chime.anchor.x}
                cy={chime.anchor.y}
                r={1.05}
                fill="currentColor"
              />
              <line
                data-testid={`breeze-chime-string-${index}`}
                x1={chime.anchor.x}
                y1={chime.anchor.y}
                x2={chime.anchor.x}
                y2={tubeY}
                stroke="currentColor"
                strokeWidth="1.05"
                strokeLinecap="round"
              />
              <rect
                data-testid={`breeze-chime-tube-${index}`}
                x={chime.anchor.x - chime.tubeWidth / 2}
                y={tubeY}
                width={chime.tubeWidth}
                height={chime.tubeHeight}
                rx={chime.tubeWidth / 2}
                fill="currentColor"
              />
              <line
                data-testid={`breeze-chime-tail-${index}`}
                x1={chime.anchor.x}
                y1={tubeBottomY}
                x2={chime.anchor.x}
                y2={tailEndY}
                stroke="currentColor"
                strokeWidth="0.95"
                strokeOpacity="0.82"
                strokeLinecap="round"
              />
              <circle
                data-testid={`breeze-chime-bob-${index}`}
                cx={chime.anchor.x}
                cy={bobCenterY}
                r={chime.bobRadius}
                fill="currentColor"
              />
            </g>
          );
        })}
      </svg>

      {/* Whisper-quiet status caption offset to the right of the centered chimes */}
      <span
        data-testid="breeze-pull-status"
        aria-live={
          phase === "refreshing" || phase === "done" ? "polite" : "off"
        }
        style={{
          left: `${statusLeft}px`,
          top: `${statusTop}px`,
        }}
        className="pointer-events-none absolute whitespace-nowrap text-[11px] leading-4 font-medium tracking-tight text-muted-foreground"
      >
        {isVisible ? statusLabel : ""}
      </span>
    </div>
  );
}
