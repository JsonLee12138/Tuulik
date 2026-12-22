import { useCallback, useEffect, useRef, useState } from "react";
import { driver, type DriveStep, type Driver, type PopoverDOM } from "driver.js";
import { CompassIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { hasOpenBlockingDialogOverlay, hasOpenNonTourModalOverlay } from "@/lib/keyboard-guard";
import {
  consumeOnboardingTourReplay,
  getOnboardingTourStatus,
  hasPendingOnboardingTourReplay,
  ONBOARDING_TOUR_ASSISTANT_OPEN_EVENT,
  ONBOARDING_TOUR_REPLAY_EVENT,
  requestOnboardingTourPrepareWorkbench,
  setOnboardingTourStatus,
  type OnboardingTourOutcome,
} from "@/lib/onboarding-tour";
import { isDataRecord, isString } from "@/lib/utils";

export type OnboardingTourRoute = "workbench" | "settings-ai" | "other";

export interface OnboardingTourControllerProps {
  autoStartEnabled?: boolean;
  currentRoute?: OnboardingTourRoute;
  navigateToRoute?: (route: "workbench" | "settings-ai") => Promise<void> | void;
}

type TourStepId =
  | "welcome"
  | "mailboxes"
  | "aiDecisionModel"
  | "aiGenerativeModel"
  | "categories"
  | "batchTriage"
  | "translation"
  | "assistant"
  | "commandPalette";

interface TourStepMeta {
  id: TourStepId;
  route: "workbench" | "settings-ai";
  step: DriveStep;
}

type PauseReason = "modal" | "assistant" | "route-away";

interface PausedTourState {
  stepIndex: number;
  stepId: TourStepId;
  targetRoute: "workbench" | "settings-ai";
  reason: PauseReason;
}

type TourStartMode = "auto" | "replay" | "resume";

type TourFinishOutcome = OnboardingTourOutcome | "aborted" | "paused" | null;

const TOTAL_STEPS = 9;
const MAX_REPLAY_WAIT_ATTEMPTS = 25;
const TRANSLATION_TARGET_SELECTOR = '[data-tour="reading-translate"]';

const TRANSLATION_DUAL_SELECTOR =
  '[data-tour="reading-translate"], [data-tour="reading-pane-empty"]';

const ASSISTANT_DUAL_SELECTOR =
  '[data-tour="assistant-dock-trigger"], [data-tour="assistant-dock-panel"]';

const INLINE_PORTAL_ALLOWED_SELECTORS: string[] = [
  '[data-slot="select-positioner"]',
  '[data-slot="select-content"]',
  '[data-slot="popover-positioner"]',
  '[data-slot="popover-content"]',
  '[data-slot="toast-viewport"]',
];

const AI_SLOT_ALLOWED_SELECTORS: string[] = [
  ...INLINE_PORTAL_ALLOWED_SELECTORS,
  '[data-tour="ai-save-bar"]',
];

function resolveTourRoute(pathname: string, tab: string | null): OnboardingTourRoute {
  if (pathname === "/") {
    return "workbench";
  }

  if (pathname === "/settings" && tab === "ai") {
    return "settings-ai";
  }

  return "other";
}

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || !("matchMedia" in window)) {
    return true;
  }

  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function hasActiveTranslateControls(): boolean {
  if (typeof document === "undefined") {
    return false;
  }

  return document.querySelector(TRANSLATION_TARGET_SELECTOR) !== null;
}

function clearExtraPopoverNodes(wrapper: HTMLElement): void {
  const extras = wrapper.querySelectorAll('[data-tuulik-tour-extra="true"]');

  for (const node of extras) {
    node.remove();
  }
}

function createRoleBadge(text: string, variant: "required" | "optional"): HTMLDivElement {
  const badge = document.createElement("div");
  badge.setAttribute("data-tuulik-tour-extra", "true");
  badge.className = `tuulik-tour-badge ${
    variant === "required" ? "tuulik-tour-badge-required" : "tuulik-tour-badge-optional"
  }`;
  badge.textContent = text;

  return badge;
}

function createDualModelCompare(
  thinkingLabel: string,
  thinkingDesc: string,
  decisionLabel: string,
  decisionDesc: string,
): HTMLDivElement {
  const container = document.createElement("div");
  container.setAttribute("data-tuulik-tour-extra", "true");
  container.className = "tuulik-tour-compare";

  const rows: Array<{ label: string; desc: string }> = [
    { label: thinkingLabel, desc: thinkingDesc },
    { label: decisionLabel, desc: decisionDesc },
  ];

  for (const row of rows) {
    const rowEl = document.createElement("div");
    rowEl.className = "tuulik-tour-compare-row";

    const labelEl = document.createElement("span");
    labelEl.className = "tuulik-tour-compare-label";
    labelEl.textContent = row.label;

    const descEl = document.createElement("span");
    descEl.className = "tuulik-tour-compare-desc";
    descEl.textContent = row.desc;

    rowEl.append(labelEl, descEl);
    container.append(rowEl);
  }

  return container;
}

function createTranslationPreviewStrip(
  locationText: string,
  langText: string,
  actionText: string,
): HTMLDivElement {
  const preview = document.createElement("div");
  preview.setAttribute("data-tuulik-tour-extra", "true");
  preview.className = "tuulik-tour-preview";

  const label = document.createElement("span");
  label.className = "tuulik-tour-preview-label";
  label.textContent = locationText;

  const chips = document.createElement("div");
  chips.className = "tuulik-tour-preview-chips";

  const langChip = document.createElement("span");
  langChip.className = "tuulik-tour-preview-chip";
  langChip.textContent = langText;

  const actionChip = document.createElement("span");
  actionChip.className = "tuulik-tour-preview-action";
  actionChip.textContent = actionText;

  chips.append(langChip, actionChip);
  preview.append(label, chips);

  return preview;
}

function createTryHint(text: string): HTMLDivElement {
  const hint = document.createElement("div");
  hint.setAttribute("data-tuulik-tour-extra", "true");
  hint.className = "tuulik-tour-try-hint";
  hint.textContent = text;

  return hint;
}

function isStepId(value: unknown): value is TourStepId {
  return (
    value === "welcome" ||
    value === "mailboxes" ||
    value === "aiDecisionModel" ||
    value === "aiGenerativeModel" ||
    value === "categories" ||
    value === "batchTriage" ||
    value === "translation" ||
    value === "assistant" ||
    value === "commandPalette"
  );
}

function readAssistantOpenDetail(event: Event): boolean | null {
  if (!(event instanceof CustomEvent)) {
    return null;
  }

  const detail = isDataRecord(event.detail) ? event.detail : null;

  if (detail?.open === true) {
    return true;
  }

  if (detail?.open === false) {
    return false;
  }

  return null;
}

export function OnboardingTourController({
  autoStartEnabled = import.meta.env.MODE !== "test",
  currentRoute: currentRouteProp,
  navigateToRoute: navigateToRouteProp,
}: OnboardingTourControllerProps = {}) {
  const { t } = useTranslation("tour");
  const router = useOptionalRouter();

  const [routerRoute, setRouterRoute] = useState<OnboardingTourRoute>(() => {
    if (!router) {
      return "workbench";
    }

    const search = router.state.location.search;
    const tab = isDataRecord(search) && isString(search.tab) ? search.tab : null;

    return resolveTourRoute(router.state.location.pathname, tab);
  });

  useEffect(() => {
    if (!router || currentRouteProp !== undefined) {
      return;
    }

    const syncRoute = () => {
      const search = router.state.location.search;
      const tab = isDataRecord(search) && isString(search.tab) ? search.tab : null;
      setRouterRoute(resolveTourRoute(router.state.location.pathname, tab));
    };

    syncRoute();

    return router.subscribe("onResolved", syncRoute);
  }, [currentRouteProp, router]);

  const activeRoute: OnboardingTourRoute = currentRouteProp ?? routerRoute;
  const canCrossPageNavigate = Boolean(navigateToRouteProp || router);

  const navigateTo = useCallback(
    async (target: "workbench" | "settings-ai") => {
      if (navigateToRouteProp) {
        await navigateToRouteProp(target);

        return;
      }

      if (!router) {
        return;
      }

      if (target === "workbench") {
        await router.navigate({ to: "/" });
      } else {
        await router.navigate({
          to: "/settings",
          search: { tab: "ai" },
        });
      }
    },
    [navigateToRouteProp, router],
  );

  const [isTourActive, setIsTourActive] = useState(false);
  const [pausedState, setPausedState] = useState<PausedTourState | null>(null);

  const driverRef = useRef<Driver | null>(null);
  const stepsMetaRef = useRef<TourStepMeta[]>([]);
  const outcomeRef = useRef<TourFinishOutcome>(null);
  const launchTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const resumeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const ignoreCloseTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const hasAttemptedAutoStartRef = useRef(false);
  const transitioningRef = useRef(false);
  const plannedRouteRef = useRef<"workbench" | "settings-ai" | null>(null);
  const replayAttemptRef = useRef(0);
  const replayNavIssuedRef = useRef(false);
  const ignoreNextAssistantCloseRef = useRef(false);
  const pausedStateRef = useRef<PausedTourState | null>(null);

  const pendingPillResumeRef = useRef<{
    stepIndex: number;
    targetRoute: "workbench" | "settings-ai";
  } | null>(null);

  const setPaused = useCallback((next: PausedTourState | null) => {
    pausedStateRef.current = next;
    setPausedState(next);
  }, []);

  const latestStateRef = useRef({
    autoStartEnabled,
    activeRoute,
    canCrossPageNavigate,
  });

  useEffect(() => {
    latestStateRef.current = {
      autoStartEnabled,
      activeRoute,
      canCrossPageNavigate,
    };
  });

  const clearLaunchTimer = useCallback(() => {
    if (launchTimerRef.current !== null) {
      clearTimeout(launchTimerRef.current);
      launchTimerRef.current = null;
    }
  }, []);

  const clearResumeTimer = useCallback(() => {
    if (resumeTimerRef.current !== null) {
      clearTimeout(resumeTimerRef.current);
      resumeTimerRef.current = null;
    }
  }, []);

  const clearIgnoreCloseTimer = useCallback(() => {
    if (ignoreCloseTimerRef.current !== null) {
      clearTimeout(ignoreCloseTimerRef.current);
      ignoreCloseTimerRef.current = null;
    }
  }, []);

  const abortActiveTour = useCallback(() => {
    clearLaunchTimer();
    clearResumeTimer();
    clearIgnoreCloseTimer();
    pendingPillResumeRef.current = null;
    transitioningRef.current = false;
    plannedRouteRef.current = null;
    const activeDriver = driverRef.current;

    if (!activeDriver) {
      return;
    }

    outcomeRef.current = "aborted";
    activeDriver.destroy();
    driverRef.current = null;
    setIsTourActive(false);
  }, [clearIgnoreCloseTimer, clearLaunchTimer, clearResumeTimer]);

  const pauseActiveTour = useCallback(
    (reason: PauseReason) => {
      const activeDriver = driverRef.current;

      if (!activeDriver?.isActive()) {
        return;
      }

      const activeIndex = activeDriver.getActiveIndex() ?? 0;
      const stepMeta = stepsMetaRef.current[activeIndex];

      if (!stepMeta) {
        return;
      }

      clearResumeTimer();
      transitioningRef.current = false;
      plannedRouteRef.current = null;
      outcomeRef.current = "paused";
      setPaused({
        stepIndex: activeIndex,
        stepId: stepMeta.id,
        targetRoute: stepMeta.route,
        reason,
      });
      activeDriver.destroy();
      driverRef.current = null;
      setIsTourActive(false);
    },
    [clearResumeTimer, setPaused],
  );

  const buildSteps = useCallback(
    (crossPageEnabled: boolean): TourStepMeta[] => {
      const hasTranslateTarget = hasActiveTranslateControls();

      return [
        {
          id: "welcome",
          route: "workbench",
          step: {
            data: { stepId: "welcome" },
            popover: {
              title: t("steps.welcome.title"),
              description: t("steps.welcome.description"),
            },
          },
        },
        {
          id: "mailboxes",
          route: "workbench",
          step: {
            element: '[data-tour="sidebar-mailboxes"]',
            waitForElement: 2500,
            data: { stepId: "mailboxes" },
            popover: {
              title: t("steps.mailboxes.title"),
              description: t("steps.mailboxes.description"),
              side: "right",
              align: "start",
              nextBtnText: crossPageEnabled ? t("actions.goToAiEngine") : t("actions.next"),
            },
          },
        },
        {
          id: "aiDecisionModel",
          route: crossPageEnabled ? "settings-ai" : "workbench",
          step: {
            element: crossPageEnabled
              ? '[data-tour="ai-decision-slot"]'
              : '[data-tour="statusbar-ai-routing"]',
            allowedElements: crossPageEnabled
              ? AI_SLOT_ALLOWED_SELECTORS
              : INLINE_PORTAL_ALLOWED_SELECTORS,
            waitForElement: crossPageEnabled ? 3000 : 1000,
            scrollIntoView: { block: "start", inline: "nearest" },
            data: { stepId: "aiDecisionModel" },
            popover: {
              title: t("steps.aiDecisionModel.title"),
              description: t("steps.aiDecisionModel.description"),
              side: crossPageEnabled ? "bottom" : "top",
              align: "center",
            },
          },
        },
        {
          id: "aiGenerativeModel",
          route: crossPageEnabled ? "settings-ai" : "workbench",
          step: {
            element: crossPageEnabled
              ? '[data-tour="ai-generative-slot"]'
              : '[data-tour="sidebar-settings"]',
            allowedElements: crossPageEnabled
              ? AI_SLOT_ALLOWED_SELECTORS
              : INLINE_PORTAL_ALLOWED_SELECTORS,
            waitForElement: crossPageEnabled ? 3000 : 1000,
            scrollIntoView: { block: "start", inline: "nearest" },
            data: { stepId: "aiGenerativeModel" },
            popover: {
              title: t("steps.aiGenerativeModel.title"),
              description: t("steps.aiGenerativeModel.description"),
              side: crossPageEnabled ? "top" : "right",
              align: "center",
              nextBtnText: crossPageEnabled ? t("actions.backToWorkbench") : t("actions.next"),
            },
          },
        },
        {
          id: "categories",
          route: "workbench",
          step: {
            element: '[data-tour="sidebar-categories"]',
            waitForElement: 2500,
            data: { stepId: "categories" },
            popover: {
              title: t("steps.categories.title"),
              description: t("steps.categories.description"),
              side: "right",
              align: "start",
            },
          },
        },
        {
          id: "batchTriage",
          route: "workbench",
          step: {
            element: '[data-tour="sidebar-batch-triage"]',
            waitForElement: 1000,
            data: { stepId: "batchTriage" },
            popover: {
              title: t("steps.batchTriage.title"),
              description: t("steps.batchTriage.description"),
              side: "right",
              align: "end",
            },
          },
        },
        {
          id: "translation",
          route: "workbench",
          step: {
            element: TRANSLATION_DUAL_SELECTOR,
            waitForElement: 0,
            data: { stepId: "translation" },
            popover: {
              title: t("steps.translation.title"),
              description: hasTranslateTarget
                ? t("steps.translation.description")
                : t("steps.translation.emptyDescription"),
              side: hasTranslateTarget ? "bottom" : "left",
              align: hasTranslateTarget ? "end" : "start",
            },
          },
        },
        {
          id: "assistant",
          route: "workbench",
          step: {
            element: ASSISTANT_DUAL_SELECTOR,
            waitForElement: 1000,
            data: { stepId: "assistant" },
            popover: {
              title: t("steps.assistant.title"),
              description: t("steps.assistant.description"),
              side: "left",
              align: "end",
            },
          },
        },
        {
          id: "commandPalette",
          route: "workbench",
          step: {
            element: '[data-tour="sidebar-command-palette"]',
            waitForElement: 1000,
            data: { stepId: "commandPalette" },
            popover: {
              title: t("steps.commandPalette.title"),
              description: t("steps.commandPalette.description"),
              side: "right",
              align: "start",
            },
          },
        },
      ];
    },
    [t],
  );

  const decoratePopover = useCallback(
    (popover: PopoverDOM, stepId: TourStepId) => {
      clearExtraPopoverNodes(popover.wrapper);

      if (stepId === "mailboxes") {
        popover.description.after(createTryHint(t("steps.mailboxes.tryHint")));

        return;
      }

      if (stepId === "aiDecisionModel") {
        popover.description.before(createRoleBadge(t("steps.aiDecisionModel.badge"), "optional"));
        popover.description.after(createTryHint(t("steps.aiDecisionModel.tryHint")));

        return;
      }

      if (stepId === "aiGenerativeModel") {
        popover.description.before(createRoleBadge(t("steps.aiGenerativeModel.badge"), "required"));
        popover.description.after(
          createDualModelCompare(
            t("steps.aiGenerativeModel.compareThinkingLabel"),
            t("steps.aiGenerativeModel.compareThinkingDesc"),
            t("steps.aiGenerativeModel.compareDecisionLabel"),
            t("steps.aiGenerativeModel.compareDecisionDesc"),
          ),
          createTryHint(t("steps.aiGenerativeModel.tryHint")),
        );

        return;
      }

      if (stepId === "categories") {
        popover.description.after(createTryHint(t("steps.categories.tryHint")));

        return;
      }

      if (stepId === "batchTriage") {
        popover.description.after(createTryHint(t("steps.batchTriage.tryHint")));

        return;
      }

      if (stepId === "translation") {
        if (hasActiveTranslateControls()) {
          popover.description.textContent = t("steps.translation.description");
          popover.description.after(createTryHint(t("steps.translation.tryHint")));
        } else {
          popover.description.textContent = t("steps.translation.emptyDescription");
          popover.description.after(
            createTranslationPreviewStrip(
              t("steps.translation.previewLocation"),
              t("steps.translation.previewLang"),
              t("steps.translation.previewAction"),
            ),
          );
        }

        return;
      }

      if (stepId === "assistant") {
        popover.description.after(createTryHint(t("steps.assistant.tryHint")));

        return;
      }

      if (stepId === "commandPalette") {
        popover.description.after(createTryHint(t("steps.commandPalette.tryHint")));
      }
    },
    [t],
  );

  const syncTranslationStepAlignment = useCallback(() => {
    const translationMeta = stepsMetaRef.current.find((item) => item.id === "translation");

    if (!translationMeta?.step.popover) {
      return;
    }

    const hasControls = hasActiveTranslateControls();
    translationMeta.step.popover.description = hasControls
      ? t("steps.translation.description")
      : t("steps.translation.emptyDescription");
    translationMeta.step.popover.side = hasControls ? "bottom" : "left";
    translationMeta.step.popover.align = hasControls ? "end" : "start";
  }, [t]);

  const navigateForStepTransition = useCallback(
    async (
      targetIndex: number,
      direction: "next" | "prev",
      activeDriver: Driver,
    ): Promise<void> => {
      if (transitioningRef.current) {
        return;
      }

      const targetMeta = stepsMetaRef.current[targetIndex];

      if (!targetMeta) {
        return;
      }

      if (targetMeta.id === "translation") {
        syncTranslationStepAlignment();
      }

      const { activeRoute: currentTourRoute, canCrossPageNavigate: crossPage } =
        latestStateRef.current;

      if (crossPage && targetMeta.route !== currentTourRoute) {
        transitioningRef.current = true;
        plannedRouteRef.current = targetMeta.route;

        try {
          await navigateTo(targetMeta.route);

          if (targetMeta.route === "workbench") {
            requestOnboardingTourPrepareWorkbench();
          }

          if (driverRef.current !== activeDriver || !activeDriver.isActive()) {
            plannedRouteRef.current = null;

            return;
          }

          if (targetMeta.id === "translation") {
            syncTranslationStepAlignment();
          }

          if (direction === "next") {
            activeDriver.moveNext();
          } else {
            activeDriver.movePrevious();
          }
        } catch (error) {
          plannedRouteRef.current = null;
          throw error;
        } finally {
          transitioningRef.current = false;
        }

        return;
      }

      if (direction === "next") {
        activeDriver.moveNext();
      } else {
        activeDriver.movePrevious();
      }
    },
    [navigateTo, syncTranslationStepAlignment],
  );

  const startTourAt = useCallback(
    (stepIndex: number, mode: TourStartMode) => {
      const current = latestStateRef.current;

      if (
        mode !== "resume" &&
        (hasOpenNonTourModalOverlay() || current.activeRoute !== "workbench")
      ) {
        return;
      }

      if (mode === "replay") {
        if (!consumeOnboardingTourReplay()) {
          return;
        }

        setPaused(null);
      } else if (mode === "auto") {
        if (
          hasAttemptedAutoStartRef.current ||
          !current.autoStartEnabled ||
          getOnboardingTourStatus() !== "unseen"
        ) {
          return;
        }
      }

      if (driverRef.current?.isActive()) {
        outcomeRef.current = "aborted";
        driverRef.current.destroy();
        driverRef.current = null;
      }

      const stepMetas = buildSteps(current.canCrossPageNavigate);
      stepsMetaRef.current = stepMetas;

      const clampedIndex = Math.max(0, Math.min(stepIndex, stepMetas.length - 1));
      const targetMeta = stepMetas[clampedIndex];

      if (targetMeta?.id === "translation") {
        syncTranslationStepAlignment();
      }

      if (mode !== "resume") {
        hasAttemptedAutoStartRef.current = true;
      }

      outcomeRef.current = null;
      transitioningRef.current = false;
      const skipLabel = t("actions.skip");

      const tourDriver = driver({
        steps: stepMetas.map((item) => item.step),
        allowedElements: INLINE_PORTAL_ALLOWED_SELECTORS,
        popoverClass: "tuulik-tour-popover",
        showProgress: true,
        progressText: "{{current}} / {{total}}",
        nextBtnText: t("actions.next"),
        prevBtnText: t("actions.prev"),
        doneBtnText: t("actions.done"),
        closeBtnLabel: t("actions.closeAria"),
        showButtons: ["next", "previous", "close"],
        allowClose: true,
        allowKeyboardControl: true,
        disableActiveInteraction: false,
        overlayClickBehavior: "none",
        animate: !prefersReducedMotion(),
        onPopoverRender: (popover, { driver: activeDriver, state }) => {
          const existingSkip = popover.wrapper.querySelectorAll('[data-tuulik-tour-skip="true"]');

          for (const node of existingSkip) {
            node.remove();
          }

          const skipButton = document.createElement("button");
          skipButton.type = "button";
          skipButton.setAttribute("data-tuulik-tour-skip", "true");
          skipButton.className = "driver-popover-footer-btn tuulik-tour-skip-btn";
          skipButton.textContent = skipLabel;
          skipButton.addEventListener("click", () => {
            outcomeRef.current = "skipped";
            setPaused(null);
            setOnboardingTourStatus("skipped");
            activeDriver.destroy();
          });

          popover.footerButtons.prepend(skipButton);

          const rawStepId = isDataRecord(state.activeStep?.data)
            ? state.activeStep.data.stepId
            : undefined;

          if (isStepId(rawStepId)) {
            decoratePopover(popover, rawStepId);
          } else {
            clearExtraPopoverNodes(popover.wrapper);
          }
        },
        onNextClick: (_element, _step, { driver: activeDriver }) => {
          if (transitioningRef.current) {
            return;
          }

          if (activeDriver.isLastStep()) {
            outcomeRef.current = "completed";
            setPaused(null);
            setOnboardingTourStatus("completed");
            activeDriver.destroy();

            return;
          }

          const activeIndex = activeDriver.getActiveIndex();

          if (activeIndex === undefined) {
            return;
          }

          void navigateForStepTransition(activeIndex + 1, "next", activeDriver);
        },
        onPrevClick: (_element, _step, { driver: activeDriver }) => {
          if (transitioningRef.current) {
            return;
          }

          const activeIndex = activeDriver.getActiveIndex();

          if (activeIndex === undefined || activeIndex <= 0) {
            return;
          }

          void navigateForStepTransition(activeIndex - 1, "prev", activeDriver);
        },
        onCloseClick: (_element, _step, { driver: activeDriver }) => {
          outcomeRef.current = "skipped";
          setPaused(null);
          setOnboardingTourStatus("skipped");
          activeDriver.destroy();
        },
        onDestroyed: (_element, _step, { reason }) => {
          const recordedOutcome = outcomeRef.current;
          driverRef.current = null;
          outcomeRef.current = null;
          transitioningRef.current = false;
          plannedRouteRef.current = null;
          setIsTourActive(false);

          if (recordedOutcome === "aborted" || recordedOutcome === "paused") {
            return;
          }

          if (recordedOutcome !== null) {
            return;
          }

          setPaused(null);
          const resolved: OnboardingTourOutcome = reason === "done" ? "completed" : "skipped";
          setOnboardingTourStatus(resolved);
        },
      });

      driverRef.current = tourDriver;
      setIsTourActive(true);
      tourDriver.drive(clampedIndex);
    },
    [
      buildSteps,
      decoratePopover,
      navigateForStepTransition,
      setPaused,
      syncTranslationStepAlignment,
      t,
    ],
  );

  const scheduleResumeAt = useCallback(
    (stepIndex: number, targetRoute: "workbench" | "settings-ai", delayMs: number) => {
      clearResumeTimer();
      resumeTimerRef.current = setTimeout(() => {
        resumeTimerRef.current = null;

        if (hasOpenBlockingDialogOverlay() || hasPendingOnboardingTourReplay()) {
          return;
        }

        if (latestStateRef.current.activeRoute !== targetRoute) {
          const currentPaused = pausedStateRef.current;

          if (currentPaused) {
            setPaused({ ...currentPaused, reason: "route-away" });
          }

          return;
        }

        setPaused(null);
        startTourAt(stepIndex, "resume");
      }, delayMs);
    },
    [clearResumeTimer, setPaused, startTourAt],
  );

  const scheduleReplayStart = useCallback(() => {
    clearLaunchTimer();
    clearResumeTimer();

    const attemptReplay = () => {
      launchTimerRef.current = null;
      setPaused(null);

      if (!hasPendingOnboardingTourReplay()) {
        replayAttemptRef.current = 0;
        replayNavIssuedRef.current = false;

        return;
      }

      const current = latestStateRef.current;

      if (current.activeRoute !== "workbench") {
        if (!current.canCrossPageNavigate) {
          replayAttemptRef.current = 0;
          replayNavIssuedRef.current = false;

          return;
        }

        if (!replayNavIssuedRef.current) {
          replayNavIssuedRef.current = true;
          void navigateTo("workbench");
        }

        if (replayAttemptRef.current < MAX_REPLAY_WAIT_ATTEMPTS) {
          replayAttemptRef.current += 1;
          const retryMs = import.meta.env.MODE === "test" ? 10 : 60;
          launchTimerRef.current = setTimeout(attemptReplay, retryMs);
        }

        return;
      }

      if (hasOpenNonTourModalOverlay()) {
        if (replayAttemptRef.current < MAX_REPLAY_WAIT_ATTEMPTS) {
          replayAttemptRef.current += 1;
          const retryMs = import.meta.env.MODE === "test" ? 10 : 60;
          launchTimerRef.current = setTimeout(attemptReplay, retryMs);
        }

        return;
      }

      replayAttemptRef.current = 0;
      replayNavIssuedRef.current = false;
      requestOnboardingTourPrepareWorkbench();

      const delayMs = import.meta.env.MODE === "test" ? 0 : 240;
      launchTimerRef.current = setTimeout(() => {
        launchTimerRef.current = null;
        startTourAt(0, "replay");
      }, delayMs);
    };

    const initialMs = import.meta.env.MODE === "test" ? 0 : 40;
    launchTimerRef.current = setTimeout(attemptReplay, initialMs);
  }, [clearLaunchTimer, clearResumeTimer, navigateTo, setPaused, startTourAt]);

  const scheduleAutoStart = useCallback(() => {
    clearLaunchTimer();
    const current = latestStateRef.current;

    if (
      hasAttemptedAutoStartRef.current ||
      pausedStateRef.current !== null ||
      !current.autoStartEnabled ||
      current.activeRoute !== "workbench" ||
      getOnboardingTourStatus() !== "unseen" ||
      hasOpenNonTourModalOverlay()
    ) {
      return;
    }

    requestOnboardingTourPrepareWorkbench();
    const delayMs = import.meta.env.MODE === "test" ? 0 : 240;

    launchTimerRef.current = setTimeout(() => {
      launchTimerRef.current = null;
      startTourAt(0, "auto");
    }, delayMs);
  }, [clearLaunchTimer, startTourAt]);

  useEffect(() => {
    return () => {
      abortActiveTour();
    };
  }, [abortActiveTour]);

  // Observe blocking dialogs/sheets to pause while open and auto-resume once closed.
  useEffect(() => {
    const isWatchingModal = isTourActive || pausedState?.reason === "modal";

    if (!isWatchingModal || typeof document === "undefined") {
      return;
    }

    const syncModalState = () => {
      const hasModal = hasOpenBlockingDialogOverlay();

      if (driverRef.current?.isActive() && !transitioningRef.current && hasModal) {
        pauseActiveTour("modal");

        return;
      }

      const currentPaused = pausedStateRef.current;

      if (currentPaused?.reason === "modal" && !hasModal && !hasPendingOnboardingTourReplay()) {
        const settleMs = import.meta.env.MODE === "test" ? 0 : 120;
        scheduleResumeAt(currentPaused.stepIndex, currentPaused.targetRoute, settleMs);
      }
    };

    const observer = new MutationObserver(syncModalState);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["hidden", "aria-hidden", "data-closed", "role", "data-slot"],
    });

    syncModalState();

    return () => {
      observer.disconnect();
    };
  }, [isTourActive, pauseActiveTour, pausedState?.reason, scheduleResumeAt]);

  // Pause spotlight cleanly while user tries the AI Assistant panel.
  useEffect(() => {
    const handleAssistantOpenChange = (event: Event) => {
      const open = readAssistantOpenDetail(event);

      if (open === null) {
        return;
      }

      if (open) {
        if (driverRef.current?.isActive() && !transitioningRef.current) {
          pauseActiveTour("assistant");
        }

        return;
      }

      if (ignoreNextAssistantCloseRef.current) {
        ignoreNextAssistantCloseRef.current = false;
        clearIgnoreCloseTimer();

        return;
      }

      const currentPaused = pausedStateRef.current;

      if (currentPaused?.reason === "assistant") {
        const settleMs = import.meta.env.MODE === "test" ? 0 : 120;
        scheduleResumeAt(currentPaused.stepIndex, currentPaused.targetRoute, settleMs);
      }
    };

    window.addEventListener(ONBOARDING_TOUR_ASSISTANT_OPEN_EVENT, handleAssistantOpenChange);

    return () => {
      window.removeEventListener(ONBOARDING_TOUR_ASSISTANT_OPEN_EVENT, handleAssistantOpenChange);
    };
  }, [clearIgnoreCloseTimer, pauseActiveTour, scheduleResumeAt]);

  // Pause if user manually navigates to another route while a step is active.
  useEffect(() => {
    if (plannedRouteRef.current !== null && plannedRouteRef.current === activeRoute) {
      plannedRouteRef.current = null;

      return;
    }

    const activeDriver = driverRef.current;

    if (!activeDriver?.isActive() || transitioningRef.current) {
      return;
    }

    const activeIndex = activeDriver.getActiveIndex();

    if (activeIndex === undefined) {
      return;
    }

    const stepMeta = stepsMetaRef.current[activeIndex];

    if (stepMeta && activeRoute !== stepMeta.route) {
      pauseActiveTour("route-away");
    }
  }, [activeRoute, pauseActiveTour]);

  useEffect(() => {
    const handleReplay = () => {
      if (hasPendingOnboardingTourReplay()) {
        replayAttemptRef.current = 0;
        replayNavIssuedRef.current = false;
        scheduleReplayStart();
      }
    };

    window.addEventListener(ONBOARDING_TOUR_REPLAY_EVENT, handleReplay);

    return () => {
      window.removeEventListener(ONBOARDING_TOUR_REPLAY_EVENT, handleReplay);
    };
  }, [scheduleReplayStart]);

  useEffect(() => {
    if (hasPendingOnboardingTourReplay()) {
      scheduleReplayStart();

      return;
    }

    scheduleAutoStart();
  }, [activeRoute, autoStartEnabled, scheduleAutoStart, scheduleReplayStart]);

  // Resume immediately once the route targeted by a Resume Pill click finishes loading.
  useEffect(() => {
    const pending = pendingPillResumeRef.current;

    if (!pending || activeRoute !== pending.targetRoute) {
      return;
    }

    pendingPillResumeRef.current = null;

    if (pending.targetRoute === "workbench") {
      requestOnboardingTourPrepareWorkbench();
    }

    const settleMs = import.meta.env.MODE === "test" ? 0 : 180;
    scheduleResumeAt(pending.stepIndex, pending.targetRoute, settleMs);
  }, [activeRoute, scheduleResumeAt]);

  const handleContinueAfterAssistant = useCallback(() => {
    const paused = pausedStateRef.current;

    if (!paused) {
      return;
    }

    clearResumeTimer();
    clearIgnoreCloseTimer();
    setPaused(null);
    ignoreNextAssistantCloseRef.current = true;
    ignoreCloseTimerRef.current = setTimeout(() => {
      ignoreCloseTimerRef.current = null;
      ignoreNextAssistantCloseRef.current = false;
    }, 300);
    requestOnboardingTourPrepareWorkbench();

    if (paused.stepIndex >= TOTAL_STEPS - 1) {
      setOnboardingTourStatus("completed");

      return;
    }

    const nextIndex = paused.stepIndex + 1;
    const nextMeta = stepsMetaRef.current[nextIndex];
    const targetRoute = nextMeta?.route ?? "workbench";
    const settleMs = import.meta.env.MODE === "test" ? 0 : 180;

    if (latestStateRef.current.activeRoute !== targetRoute) {
      if (!latestStateRef.current.canCrossPageNavigate) {
        return;
      }

      pendingPillResumeRef.current = { stepIndex: nextIndex, targetRoute };
      void navigateTo(targetRoute);

      return;
    }

    scheduleResumeAt(nextIndex, targetRoute, settleMs);
  }, [clearIgnoreCloseTimer, clearResumeTimer, navigateTo, scheduleResumeAt, setPaused]);

  const handleResumePaused = useCallback(() => {
    const paused = pausedStateRef.current;

    if (!paused) {
      return;
    }

    clearResumeTimer();
    setPaused(null);

    if (latestStateRef.current.activeRoute !== paused.targetRoute) {
      if (!latestStateRef.current.canCrossPageNavigate) {
        return;
      }

      pendingPillResumeRef.current = {
        stepIndex: paused.stepIndex,
        targetRoute: paused.targetRoute,
      };
      void navigateTo(paused.targetRoute);

      return;
    }

    if (paused.targetRoute === "workbench") {
      requestOnboardingTourPrepareWorkbench();
    }

    const settleMs = import.meta.env.MODE === "test" ? 0 : 200;
    scheduleResumeAt(paused.stepIndex, paused.targetRoute, settleMs);
  }, [clearResumeTimer, navigateTo, scheduleResumeAt, setPaused]);

  const handleExitPaused = useCallback(() => {
    clearLaunchTimer();
    clearResumeTimer();
    clearIgnoreCloseTimer();
    pendingPillResumeRef.current = null;
    ignoreNextAssistantCloseRef.current = false;
    setPaused(null);
    setOnboardingTourStatus("skipped");
  }, [clearIgnoreCloseTimer, clearLaunchTimer, clearResumeTimer, setPaused]);

  if (!pausedState || (pausedState.reason !== "assistant" && pausedState.reason !== "route-away")) {
    return null;
  }

  const currentNumber = pausedState.stepIndex + 1;
  const isAssistantPause = pausedState.reason === "assistant";

  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="onboarding-tour-resume-pill"
      className="fixed bottom-9 left-1/2 z-50 flex max-w-[calc(100vw-2rem)] -translate-x-1/2 items-center gap-2 rounded-full border border-border bg-popover/95 px-3 py-1.5 text-xs text-popover-foreground shadow-lg backdrop-blur-sm"
    >
      <CompassIcon className="size-3.5 shrink-0 text-primary" aria-hidden="true" />
      <span className="truncate font-medium">
        {isAssistantPause
          ? t("resumeBar.assistantLabel", { current: currentNumber, total: TOTAL_STEPS })
          : t("resumeBar.pausedLabel", { current: currentNumber, total: TOTAL_STEPS })}
      </span>
      <Button
        type="button"
        size="xs"
        className="h-6 shrink-0 rounded-full px-2.5 text-[11px]"
        onClick={isAssistantPause ? handleContinueAfterAssistant : handleResumePaused}
      >
        {isAssistantPause ? t("resumeBar.continueNext") : t("resumeBar.resume")}
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="xs"
        className="h-6 shrink-0 rounded-full px-2 text-[11px] text-muted-foreground hover:text-foreground"
        onClick={handleExitPaused}
      >
        {t("resumeBar.exit")}
      </Button>
    </div>
  );
}
