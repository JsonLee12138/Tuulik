import { cn } from "@/lib/utils";
import {
  CHIME_ROPE_VIEWBOX_HEIGHT,
  CHIME_ROPE_VIEWBOX_WIDTH,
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
  const isVisible = phase !== "idle" || pullDistance > 0.5;
  const geometry = computeWindChimeGeometry(phase, pullDistance, reducedMotion);
  const { height, progress, ropePath, chimes } = geometry;
  const ribbonSag = 4 + Math.min(18, height * 0.24);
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

  return (
    <div
      data-testid="breeze-pull-refresh"
      data-phase={phase}
      data-reduced-motion={reducedMotion ? "true" : "false"}
      style={{
        height: `${height}px`,
        transition:
          phase === "pulling" || phase === "ready" || reducedMotion
            ? "none"
            : "height 220ms cubic-bezier(0.22, 1, 0.36, 1)",
      }}
      className={cn(
        "relative flex w-full shrink-0 select-none items-start justify-center overflow-hidden border-border/50 bg-background/85 text-foreground",
        isVisible ? "border-b opacity-100" : "border-b-0 opacity-0",
      )}
    >
      {/* Top translucent breeze wash without a competing detached rope stroke */}
      <svg
        viewBox="0 0 360 36"
        preserveAspectRatio="none"
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-8 w-full text-primary/20 dark:text-primary/30"
      >
        <path
          d={`M 0 0 Q 180 ${ribbonSag * 0.9}, 360 0 L 360 0 L 0 0 Z`}
          fill="currentColor"
          fillOpacity={0.14 * progress + 0.04}
        />
      </svg>

      {/* Wind-chime trio strictly anchored to the quadratic Bezier rope */}
      <div className="relative z-10 flex items-center gap-2 px-3">
        <svg
          viewBox={`0 0 ${CHIME_ROPE_VIEWBOX_WIDTH} ${CHIME_ROPE_VIEWBOX_HEIGHT}`}
          aria-hidden="true"
          className="h-11 w-[120px] shrink-0 text-foreground/85"
        >
          <path
            data-testid="breeze-chime-rope"
            d={ropePath}
            fill="none"
            stroke="currentColor"
            strokeWidth="1.45"
            strokeLinecap="round"
          />
          {chimes.map((chime, index) => {
            const lineEndY = chime.anchor.y + chime.dropLength;
            const bobCenterY = lineEndY + chime.radius + 0.4;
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
                  r={0.85}
                  fill="currentColor"
                />
                <line
                  data-testid={`breeze-chime-string-${index}`}
                  x1={chime.anchor.x}
                  y1={chime.anchor.y}
                  x2={chime.anchor.x}
                  y2={lineEndY}
                  stroke="currentColor"
                  strokeWidth="1.35"
                  strokeLinecap="round"
                />
                <circle
                  data-testid={`breeze-chime-bob-${index}`}
                  cx={chime.anchor.x}
                  cy={bobCenterY}
                  r={chime.radius}
                  fill="currentColor"
                />
              </g>
            );
          })}
        </svg>
        <span
          aria-live={
            phase === "refreshing" || phase === "done" ? "polite" : "off"
          }
          className="text-[11px] font-medium tracking-tight text-muted-foreground"
        >
          {isVisible ? statusLabel : ""}
        </span>
      </div>
    </div>
  );
}
