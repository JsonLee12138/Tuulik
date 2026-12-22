import * as React from "react";
import interact from "interactjs";
import { BotIcon, SquareIcon, XIcon } from "@animateicons/react/lucide";
import { AlertCircleIcon, CheckCircle2Icon, Loader2Icon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  notifyOnboardingTourAssistantOpenChange,
  ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT,
} from "@/lib/onboarding-tour";
import type { AssistantContextSnapshot } from "@/services/transport";
import { IDLE_ASSISTANT_RUN_STATUS, type AssistantRunStatusSnapshot } from "./assistant-run-status";
import type { AssistantComposeDraftPrefill } from "./a2ui-tuulik-catalog";

const LazyAssistantPanel = React.lazy(() => import("./assistant-panel"));

const DOCK_BOTTOM_STORAGE_KEY = "tuulik.assistantDockBottomPx";
const DEFAULT_DOCK_BOTTOM_PX = 32;
const MIN_DOCK_BOTTOM_PX = 24;
const TRIGGER_TOP_MARGIN_PX = 68;
const PANEL_HEIGHT_MARGIN_PX = 544;
const DRAG_CLICK_THRESHOLD_PX = 4;

function clampDockBottom(value: number, viewportHeight: number): number {
  const maxBottom = Math.max(MIN_DOCK_BOTTOM_PX, viewportHeight - TRIGGER_TOP_MARGIN_PX);

  return Math.min(maxBottom, Math.max(MIN_DOCK_BOTTOM_PX, Math.round(value)));
}

function readStoredDockBottom(): number {
  if (typeof window === "undefined") {
    return DEFAULT_DOCK_BOTTOM_PX;
  }

  try {
    const raw = window.localStorage.getItem(DOCK_BOTTOM_STORAGE_KEY);
    const parsed = raw !== null ? Number(raw) : Number.NaN;

    if (Number.isFinite(parsed)) {
      return clampDockBottom(parsed, window.innerHeight);
    }
  } catch {
    // Ignore storage access errors in restricted contexts.
  }

  return clampDockBottom(DEFAULT_DOCK_BOTTOM_PX, window.innerHeight);
}

function saveStoredDockBottom(value: number): void {
  try {
    window.localStorage.setItem(DOCK_BOTTOM_STORAGE_KEY, String(value));
  } catch {
    // Ignore storage access errors.
  }
}

export interface AssistantDockProps {
  contextSnapshot?: AssistantContextSnapshot | null;
  initialRunStatus?: AssistantRunStatusSnapshot;
  onOpenMessage?: (messageId: string) => void;
  onOpenComposeDraft?: (draft: AssistantComposeDraftPrefill) => void;
}

export function AssistantDock({
  contextSnapshot,
  initialRunStatus,
  onOpenMessage,
  onOpenComposeDraft,
}: AssistantDockProps) {
  const [open, setOpen] = React.useState(false);
  const [hasOpened, setHasOpened] = React.useState(false);
  const [dockBottomPx, setDockBottomPx] = React.useState<number>(readStoredDockBottom);
  const [dragOffset, setDragOffset] = React.useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [isDragging, setIsDragging] = React.useState(false);

  const [runStatus, setRunStatus] = React.useState<AssistantRunStatusSnapshot>(
    initialRunStatus ?? IDLE_ASSISTANT_RUN_STATUS,
  );

  const [minimizedCompletionPhase, setMinimizedCompletionPhase] = React.useState<
    "completed" | "error" | null
  >(null);

  const triggerWrapRef = React.useRef<HTMLDivElement | null>(null);
  const dragOffsetRef = React.useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const dockBottomRef = React.useRef<number>(dockBottomPx);
  const dragTotalRef = React.useRef<number>(0);
  const wasDraggedRef = React.useRef<boolean>(false);
  const prevPhaseRef = React.useRef<AssistantRunStatusSnapshot["phase"]>(runStatus.phase);
  const openRef = React.useRef<boolean>(open);
  const cancelRunRef = React.useRef<(() => Promise<void>) | null>(null);

  const botIcon = useAnimatedIcon({ initial: true, hover: true });
  const stopIcon = useAnimatedIcon({ initial: false, hover: true });
  const dismissIcon = useAnimatedIcon({ initial: false, hover: true });

  React.useEffect(() => {
    dockBottomRef.current = dockBottomPx;
  }, [dockBottomPx]);

  React.useEffect(() => {
    const prevOpen = openRef.current;
    openRef.current = open;

    if (prevOpen !== open) {
      notifyOnboardingTourAssistantOpenChange(open);
    }
  }, [open]);

  const handleRunStatusChange = React.useCallback((next: AssistantRunStatusSnapshot) => {
    const prevPhase = prevPhaseRef.current;
    prevPhaseRef.current = next.phase;
    setRunStatus(next);

    if (
      !openRef.current &&
      prevPhase === "running" &&
      (next.phase === "completed" || next.phase === "error")
    ) {
      setMinimizedCompletionPhase(next.phase);
    }

    if (next.phase === "running") {
      setMinimizedCompletionPhase(null);
    }
  }, []);

  const handleOpenPanel = React.useCallback(() => {
    setHasOpened(true);
    setOpen(true);
    setMinimizedCompletionPhase(null);
  }, []);

  React.useEffect(() => {
    const handlePrepareWorkbench = () => {
      setOpen(false);
    };

    window.addEventListener(ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT, handlePrepareWorkbench);

    return () => {
      window.removeEventListener(ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT, handlePrepareWorkbench);
    };
  }, []);

  React.useEffect(() => {
    const handleResize = () => {
      setDockBottomPx((prev) => {
        const clamped = clampDockBottom(prev, window.innerHeight);

        if (clamped !== prev) {
          saveStoredDockBottom(clamped);
        }

        return clamped;
      });
    };

    window.addEventListener("resize", handleResize);

    return () => {
      window.removeEventListener("resize", handleResize);
    };
  }, []);

  React.useEffect(() => {
    const el = triggerWrapRef.current;

    if (open || !el) {
      return;
    }

    const interactable = interact(el).draggable({
      inertia: false,
      listeners: {
        start() {
          dragTotalRef.current = 0;
          wasDraggedRef.current = false;
          dragOffsetRef.current = { x: 0, y: 0 };
          setDragOffset({ x: 0, y: 0 });
          setIsDragging(true);
        },
        move(event) {
          dragTotalRef.current += Math.hypot(event.dx, event.dy);

          if (dragTotalRef.current > DRAG_CLICK_THRESHOLD_PX) {
            wasDraggedRef.current = true;
          }

          const next = {
            x: dragOffsetRef.current.x + event.dx,
            y: dragOffsetRef.current.y + event.dy,
          };

          dragOffsetRef.current = next;
          setDragOffset(next);
        },
        end() {
          const finalOffset = dragOffsetRef.current;

          const nextBottom = clampDockBottom(
            dockBottomRef.current - finalOffset.y,
            window.innerHeight,
          );

          dockBottomRef.current = nextBottom;
          setDockBottomPx(nextBottom);
          saveStoredDockBottom(nextBottom);

          dragOffsetRef.current = { x: 0, y: 0 };
          setDragOffset({ x: 0, y: 0 });
          setIsDragging(false);
        },
      },
    });

    return () => {
      interactable.unset();
    };
  }, [open]);

  const panelBottomPx =
    typeof window === "undefined"
      ? dockBottomPx
      : Math.min(
          Math.max(MIN_DOCK_BOTTOM_PX, window.innerHeight - PANEL_HEIGHT_MARGIN_PX),
          Math.max(MIN_DOCK_BOTTOM_PX, dockBottomPx),
        );

  const isRunning = runStatus.phase === "running";
  const showStatusCard = !open && (isRunning || minimizedCompletionPhase !== null);

  const statusCardPhase = isRunning ? "running" : (minimizedCompletionPhase ?? "completed");

  const statusCardLabel = isRunning
    ? runStatus.statusLabel || "正在运行…"
    : statusCardPhase === "error"
      ? "运行出错"
      : "回复已完成";

  const statusCardDetail = runStatus.detailText ?? "点击展开查看";

  return (
    <>
      {!open && (
        <div
          ref={triggerWrapRef}
          data-tour="assistant-dock-trigger"
          style={{
            bottom: `${dockBottomPx}px`,
            transform: `translate3d(${dragOffset.x}px, ${dragOffset.y}px, 0)`,
            touchAction: "none",
          }}
          className={`fixed right-4 z-40 select-none ${
            isDragging
              ? "cursor-grabbing"
              : "cursor-grab transition-transform duration-200 ease-out"
          }`}
        >
          {showStatusCard && (
            <div
              role="status"
              aria-live="polite"
              data-testid="assistant-minimized-status-popover"
              onClick={handleOpenPanel}
              className="absolute top-1/2 right-[calc(100%+10px)] flex w-56 max-w-[calc(100vw-6rem)] -translate-y-1/2 cursor-pointer items-center gap-2 rounded-xl bg-popover px-3 py-2 text-popover-foreground shadow-lg ring-1 ring-foreground/10 transition-colors hover:bg-accent/60"
            >
              <span
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 -right-[5px] size-2.5 -translate-y-1/2 rotate-45 border-t border-r border-foreground/10 bg-popover"
              />
              <span className="shrink-0">
                {statusCardPhase === "running" ? (
                  <Loader2Icon
                    className="size-3.5 animate-spin text-emerald-500"
                    aria-hidden="true"
                  />
                ) : statusCardPhase === "error" ? (
                  <AlertCircleIcon className="size-3.5 text-destructive" aria-hidden="true" />
                ) : (
                  <CheckCircle2Icon className="size-3.5 text-emerald-500" aria-hidden="true" />
                )}
              </span>
              <div className="min-w-0 flex-1">
                <p className="truncate text-xs font-medium leading-tight text-foreground">
                  {statusCardLabel}
                </p>
                <p className="truncate text-[11px] leading-tight text-muted-foreground">
                  {statusCardDetail}
                </p>
              </div>
              {statusCardPhase === "running" ? (
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <button
                        type="button"
                        aria-label="停止运行"
                        onClick={(event) => {
                          event.stopPropagation();
                          void cancelRunRef.current?.();
                        }}
                        className="inline-flex size-5 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-destructive/15 hover:text-destructive"
                        {...stopIcon.triggerProps}
                      />
                    }
                  >
                    <SquareIcon size={10} className="size-2.5" {...stopIcon.iconProps} />
                  </TooltipTrigger>
                  <TooltipContent side="top">停止运行</TooltipContent>
                </Tooltip>
              ) : (
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <button
                        type="button"
                        aria-label="关闭提示"
                        onClick={(event) => {
                          event.stopPropagation();
                          setMinimizedCompletionPhase(null);
                        }}
                        className="inline-flex size-5 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
                        {...dismissIcon.triggerProps}
                      />
                    }
                  >
                    <XIcon size={11} className="size-3" {...dismissIcon.iconProps} />
                  </TooltipTrigger>
                  <TooltipContent side="top">关闭提示</TooltipContent>
                </Tooltip>
              )}
            </div>
          )}

          <Tooltip open={isDragging || showStatusCard ? false : undefined}>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  size="icon"
                  radius="full"
                  className="relative size-11 shadow-lg"
                  onClick={() => {
                    if (wasDraggedRef.current) {
                      wasDraggedRef.current = false;

                      return;
                    }

                    handleOpenPanel();
                  }}
                  aria-label="打开 AI 小助手"
                  data-testid="assistant-dock-trigger"
                  {...botIcon.triggerProps}
                />
              }
            >
              <BotIcon
                size={20}
                className={isRunning ? "size-5 animate-pulse" : "size-5"}
                {...botIcon.iconProps}
              />
              {isRunning && (
                <span
                  aria-hidden="true"
                  className="absolute -top-0.5 -right-0.5 size-2.5 rounded-full bg-emerald-500 ring-2 ring-background animate-pulse"
                />
              )}
            </TooltipTrigger>
            <TooltipContent side="left">AI 小助手（拖拽可调整右侧停靠高度）</TooltipContent>
          </Tooltip>
        </div>
      )}

      {hasOpened && (
        <React.Suspense
          fallback={
            open ? (
              <div
                data-testid="assistant-dock-loading"
                style={{ bottom: `${panelBottomPx}px` }}
                className="fixed right-4 z-40 flex h-[520px] w-[380px] max-w-[calc(100vw-2rem)] max-h-[calc(100vh-4rem)] items-center justify-center rounded-2xl border border-border bg-background shadow-2xl"
              >
                <Loader2Icon
                  className="size-5 animate-spin text-muted-foreground"
                  aria-hidden="true"
                />
              </div>
            ) : null
          }
        >
          <LazyAssistantPanel
            contextSnapshot={contextSnapshot}
            dockBottomPx={panelBottomPx}
            open={open}
            onClose={() => setOpen(false)}
            onOpenMessage={onOpenMessage}
            onOpenComposeDraft={onOpenComposeDraft}
            onRunStatusChange={handleRunStatusChange}
            cancelRunRef={cancelRunRef}
          />
        </React.Suspense>
      )}
    </>
  );
}
