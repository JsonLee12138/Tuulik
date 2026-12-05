import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";
import {
  PULL_MAX_DISTANCE,
  PULL_REST_HEIGHT,
  PULL_TRIGGER_THRESHOLD,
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
  const { t } = useTranslation("sync");
  const isVisible = phase !== "idle" || pullDistance > 0.5;
  const height =
    phase === "refreshing" || phase === "done"
      ? PULL_REST_HEIGHT
      : Math.max(0, Math.min(PULL_MAX_DISTANCE, pullDistance));
  const progress = Math.max(0, Math.min(1, height / PULL_TRIGGER_THRESHOLD));
  const ribbonSag = 4 + Math.min(18, height * 0.24);
  const rippleAmp = reducedMotion
    ? 0
    : phase === "refreshing"
      ? 2.4
      : progress * 1.6;
  const statusLabel =
    phase === "done"
      ? fetchedCount && fetchedCount > 0
        ? t("pullRefresh.newCount", { count: fetchedCount })
        : t("pullRefresh.updated")
      : phase === "refreshing"
        ? t("pullRefresh.refreshing")
        : phase === "ready"
          ? t("pullRefresh.releaseHint")
          : t("pullRefresh.pullHint");

  const isAnimated =
    !reducedMotion && (phase === "refreshing" || phase === "ready");
  const dropLeft = 7 + progress * 6;
  const dropMid = 10 + progress * 9;
  const dropRight = 8.5 + progress * 7.5;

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
        "relative flex w-full shrink-0 select-none items-center justify-center overflow-hidden border-border/50 bg-background/85 text-foreground",
        isVisible ? "border-b opacity-100" : "border-b-0 opacity-0",
      )}
    >
      {/* Top translucent breeze ribbon arc */}
      <svg
        viewBox="0 0 360 36"
        preserveAspectRatio="none"
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-8 w-full text-primary/20 dark:text-primary/30"
      >
        <path
          d={`M 0 1 Q 90 ${1 + ribbonSag - rippleAmp}, 180 ${1 + ribbonSag} T 360 1`}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.25"
          vectorEffect="non-scaling-stroke"
        />
        <path
          d={`M 0 0 Q 180 ${ribbonSag * 0.9}, 360 0 L 360 0 L 0 0 Z`}
          fill="currentColor"
          fillOpacity={0.14 * progress + 0.04}
        />
      </svg>

      {/* Wind-chime trio echoing TuulikMark */}
      <div className="relative z-10 flex items-center gap-2 px-3">
        <svg
          viewBox="0 0 36 28"
          aria-hidden="true"
          className="h-6 w-7 shrink-0 text-foreground/85"
        >
          <path
            d="M4 3.5h28"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
          />
          <g
            style={{
              transformBox: "view-box",
              transformOrigin: "10px 3.5px",
              transform:
                phase === "ready" && !reducedMotion
                  ? "rotate(-6deg)"
                  : undefined,
              animation:
                isAnimated && phase === "refreshing"
                  ? "tuulik-chime-sway 1.15s ease-in-out 0ms infinite"
                  : undefined,
            }}
          >
            <line
              x1="10"
              y1="3.5"
              x2="10"
              y2={3.5 + dropLeft}
              stroke="currentColor"
              strokeWidth="1.4"
              strokeLinecap="round"
            />
            <circle cx="10" cy={5.5 + dropLeft} r="1.45" fill="currentColor" />
          </g>
          <g
            style={{
              transformBox: "view-box",
              transformOrigin: "18px 3.5px",
              transform:
                phase === "ready" && !reducedMotion
                  ? "rotate(5deg)"
                  : undefined,
              animation:
                isAnimated && phase === "refreshing"
                  ? "tuulik-chime-sway 1.15s ease-in-out 150ms infinite"
                  : undefined,
            }}
          >
            <line
              x1="18"
              y1="3.5"
              x2="18"
              y2={3.5 + dropMid}
              stroke="currentColor"
              strokeWidth="1.4"
              strokeLinecap="round"
            />
            <circle cx="18" cy={5.5 + dropMid} r="1.55" fill="currentColor" />
          </g>
          <g
            style={{
              transformBox: "view-box",
              transformOrigin: "26px 3.5px",
              transform:
                phase === "ready" && !reducedMotion
                  ? "rotate(-4deg)"
                  : undefined,
              animation:
                isAnimated && phase === "refreshing"
                  ? "tuulik-chime-sway 1.15s ease-in-out 300ms infinite"
                  : undefined,
            }}
          >
            <line
              x1="26"
              y1="3.5"
              x2="26"
              y2={3.5 + dropRight}
              stroke="currentColor"
              strokeWidth="1.4"
              strokeLinecap="round"
            />
            <circle cx="26" cy={5.5 + dropRight} r="1.45" fill="currentColor" />
          </g>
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
