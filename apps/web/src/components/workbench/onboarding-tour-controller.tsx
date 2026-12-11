import { useCallback, useEffect, useRef } from "react";
import { driver, type DriveStep, type Driver } from "driver.js";
import { useTranslation } from "react-i18next";
import { useSidebar } from "@/components/ui/sidebar";
import { hasOpenModalOverlay } from "@/lib/keyboard-guard";
import {
  consumeOnboardingTourReplay,
  getOnboardingTourStatus,
  hasPendingOnboardingTourReplay,
  ONBOARDING_TOUR_REPLAY_EVENT,
  setOnboardingTourStatus,
  type OnboardingTourOutcome,
} from "@/lib/onboarding-tour";

export interface OnboardingTourControllerProps {
  autoStartEnabled: boolean;
  isBlockedByModal: boolean;
}

type TourFinishOutcome = OnboardingTourOutcome | "aborted" | null;

function isElementAvailableForTour(selector: string): boolean {
  if (typeof document === "undefined") {
    return false;
  }
  const el = document.querySelector(selector);
  if (!(el instanceof HTMLElement) || !el.isConnected) {
    return false;
  }
  if (el.closest("[hidden]") !== null) {
    return false;
  }
  const style = window.getComputedStyle(el);
  return style.display !== "none" && style.visibility !== "hidden";
}

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return true;
  }
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export function OnboardingTourController({
  autoStartEnabled,
  isBlockedByModal,
}: OnboardingTourControllerProps) {
  const { t } = useTranslation("tour");
  const { open, setOpen, isMobile } = useSidebar();

  const driverRef = useRef<Driver | null>(null);
  const outcomeRef = useRef<TourFinishOutcome>(null);
  const launchTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const hasAttemptedAutoStartRef = useRef(false);
  const latestStateRef = useRef({
    autoStartEnabled,
    isBlockedByModal,
    open,
    isMobile,
  });

  useEffect(() => {
    latestStateRef.current = {
      autoStartEnabled,
      isBlockedByModal,
      open,
      isMobile,
    };
  });

  const clearLaunchTimer = useCallback(() => {
    if (launchTimerRef.current !== null) {
      clearTimeout(launchTimerRef.current);
      launchTimerRef.current = null;
    }
  }, []);

  const abortActiveTour = useCallback(() => {
    clearLaunchTimer();
    const activeDriver = driverRef.current;
    if (!activeDriver) {
      return;
    }
    outcomeRef.current = "aborted";
    activeDriver.destroy();
    driverRef.current = null;
  }, [clearLaunchTimer]);

  const buildSteps = useCallback((): DriveStep[] => {
    const welcomeStep: DriveStep = {
      popover: {
        title: t("steps.welcome.title"),
        description: t("steps.welcome.description"),
      },
    };

    const targetedCandidates: Array<{ selector: string; step: DriveStep }> = [
      {
        selector: '[data-tour="sidebar-mailboxes"]',
        step: {
          element: '[data-tour="sidebar-mailboxes"]',
          popover: {
            title: t("steps.mailboxes.title"),
            description: t("steps.mailboxes.description"),
            side: "right",
            align: "start",
          },
        },
      },
      {
        selector: '[data-tour="sidebar-categories"]',
        step: {
          element: '[data-tour="sidebar-categories"]',
          popover: {
            title: t("steps.categories.title"),
            description: t("steps.categories.description"),
            side: "right",
            align: "start",
          },
        },
      },
      {
        selector: '[data-tour="sidebar-batch-triage"]',
        step: {
          element: '[data-tour="sidebar-batch-triage"]',
          popover: {
            title: t("steps.batchTriage.title"),
            description: t("steps.batchTriage.description"),
            side: "right",
            align: "end",
          },
        },
      },
      {
        selector: '[data-tour="sidebar-command-palette"]',
        step: {
          element: '[data-tour="sidebar-command-palette"]',
          popover: {
            title: t("steps.commandPalette.title"),
            description: t("steps.commandPalette.description"),
            side: "right",
            align: "start",
          },
        },
      },
      {
        selector: '[data-tour="sidebar-settings"]',
        step: {
          element: '[data-tour="sidebar-settings"]',
          popover: {
            title: t("steps.settings.title"),
            description: t("steps.settings.description"),
            side: "right",
            align: "end",
          },
        },
      },
    ];

    const availableTargeted = targetedCandidates
      .filter((candidate) => isElementAvailableForTour(candidate.selector))
      .map((candidate) => candidate.step);

    return [welcomeStep, ...availableTargeted];
  }, [t]);

  const startTourNow = useCallback(
    (forceReplay: boolean) => {
      const current = latestStateRef.current;
      if (current.isBlockedByModal || hasOpenModalOverlay()) {
        return;
      }
      if (forceReplay) {
        if (!consumeOnboardingTourReplay()) {
          return;
        }
      } else if (
        hasAttemptedAutoStartRef.current ||
        !current.autoStartEnabled ||
        getOnboardingTourStatus() !== "unseen"
      ) {
        return;
      }

      if (driverRef.current?.isActive()) {
        outcomeRef.current = "aborted";
        driverRef.current.destroy();
        driverRef.current = null;
      }

      const steps = buildSteps();
      if (steps.length === 0) {
        return;
      }

      hasAttemptedAutoStartRef.current = true;
      outcomeRef.current = null;
      const skipLabel = t("actions.skip");

      const tourDriver = driver({
        steps,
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
        disableActiveInteraction: true,
        animate: !prefersReducedMotion(),
        onPopoverRender: (popover, { driver: activeDriver }) => {
          const existingSkip = popover.wrapper.querySelectorAll(
            '[data-tuulik-tour-skip="true"]',
          );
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
            setOnboardingTourStatus("skipped");
            activeDriver.destroy();
          });

          popover.footerButtons.prepend(skipButton);
        },
        onNextClick: (_element, _step, { driver: activeDriver }) => {
          if (activeDriver.isLastStep()) {
            outcomeRef.current = "completed";
            setOnboardingTourStatus("completed");
            activeDriver.destroy();
            return;
          }
          activeDriver.moveNext();
        },
        onCloseClick: (_element, _step, { driver: activeDriver }) => {
          outcomeRef.current = "skipped";
          setOnboardingTourStatus("skipped");
          activeDriver.destroy();
        },
        onDestroyed: (_element, _step, { reason }) => {
          const recordedOutcome = outcomeRef.current;
          driverRef.current = null;
          outcomeRef.current = null;
          if (recordedOutcome === "aborted" || recordedOutcome !== null) {
            return;
          }
          const resolved: OnboardingTourOutcome =
            reason === "done" ? "completed" : "skipped";
          setOnboardingTourStatus(resolved);
        },
      });

      driverRef.current = tourDriver;
      tourDriver.drive(0);
    },
    [buildSteps, t],
  );

  const scheduleTourStart = useCallback(
    (forceReplay: boolean) => {
      clearLaunchTimer();
      const current = latestStateRef.current;
      if (current.isBlockedByModal || hasOpenModalOverlay()) {
        return;
      }

      const needsSidebarExpand = !current.isMobile && !current.open;
      if (needsSidebarExpand) {
        setOpen(true);
      }

      const delayMs =
        import.meta.env.MODE === "test"
          ? 0
          : needsSidebarExpand
            ? 240
            : forceReplay
              ? 40
              : 240;

      launchTimerRef.current = setTimeout(() => {
        launchTimerRef.current = null;
        startTourNow(forceReplay);
      }, delayMs);
    },
    [clearLaunchTimer, setOpen, startTourNow],
  );

  // Stop active tour immediately if a modal opens or on unmount.
  useEffect(() => {
    if (isBlockedByModal) {
      abortActiveTour();
    }
  }, [abortActiveTour, isBlockedByModal]);

  useEffect(() => {
    return () => {
      abortActiveTour();
    };
  }, [abortActiveTour]);

  // Listen for manual replay requests while mounted on the workbench.
  useEffect(() => {
    const handleReplay = () => {
      if (hasPendingOnboardingTourReplay()) {
        scheduleTourStart(true);
      }
    };
    window.addEventListener(ONBOARDING_TOUR_REPLAY_EVENT, handleReplay);
    return () => {
      window.removeEventListener(ONBOARDING_TOUR_REPLAY_EVENT, handleReplay);
    };
  }, [scheduleTourStart]);

  // Trigger on mount if replay was queued from Settings, or on first-ever entry.
  useEffect(() => {
    if (isBlockedByModal) {
      return;
    }
    if (hasPendingOnboardingTourReplay()) {
      scheduleTourStart(true);
      return;
    }
    if (
      !hasAttemptedAutoStartRef.current &&
      autoStartEnabled &&
      getOnboardingTourStatus() === "unseen"
    ) {
      scheduleTourStart(false);
    }
  }, [autoStartEnabled, isBlockedByModal, scheduleTourStart]);

  return null;
}
