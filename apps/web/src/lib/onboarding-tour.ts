import { useCallback, useEffect, useState } from "react";

const ONBOARDING_TOUR_STORAGE_KEY = "tuulik.onboardingTour.v2";
const ONBOARDING_TOUR_STATUS_EVENT = "tuulik:onboarding-tour-status-changed";
export const ONBOARDING_TOUR_REPLAY_EVENT = "tuulik:onboarding-tour-replay-requested";
export const ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT = "tuulik:onboarding-tour-prepare-workbench";
export const ONBOARDING_TOUR_ASSISTANT_OPEN_EVENT = "tuulik:onboarding-tour-assistant-open-changed";

export type OnboardingTourStatus = "unseen" | "completed" | "skipped";

export type OnboardingTourOutcome = Exclude<OnboardingTourStatus, "unseen">;

let pendingOnboardingTourReplay = false;

export function getOnboardingTourStatus(): OnboardingTourStatus {
  if (typeof window === "undefined") {
    return "unseen";
  }

  try {
    const raw = window.localStorage.getItem(ONBOARDING_TOUR_STORAGE_KEY);

    if (raw === "completed" || raw === "skipped") {
      return raw;
    }

    return "unseen";
  } catch {
    return "unseen";
  }
}

export function setOnboardingTourStatus(status: OnboardingTourOutcome): void {
  if (typeof window === "undefined") {
    return;
  }

  try {
    window.localStorage.setItem(ONBOARDING_TOUR_STORAGE_KEY, status);
    window.dispatchEvent(
      new CustomEvent<OnboardingTourStatus>(ONBOARDING_TOUR_STATUS_EVENT, {
        detail: status,
      }),
    );
  } catch {
    // Ignore storage quota or restricted-context failures in headless tests.
  }
}

export function requestOnboardingTourReplay(): void {
  pendingOnboardingTourReplay = true;

  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(ONBOARDING_TOUR_REPLAY_EVENT));
  }
}

export function hasPendingOnboardingTourReplay(): boolean {
  return pendingOnboardingTourReplay;
}

export function consumeOnboardingTourReplay(): boolean {
  if (!pendingOnboardingTourReplay) {
    return false;
  }

  pendingOnboardingTourReplay = false;

  return true;
}

export function requestOnboardingTourPrepareWorkbench(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(ONBOARDING_TOUR_PREPARE_WORKBENCH_EVENT));
  }
}

export function notifyOnboardingTourAssistantOpenChange(open: boolean): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(
      new CustomEvent<{ open: boolean }>(ONBOARDING_TOUR_ASSISTANT_OPEN_EVENT, {
        detail: { open },
      }),
    );
  }
}

export function useOnboardingTourStatus(): [
  OnboardingTourStatus,
  (status: OnboardingTourOutcome) => void,
] {
  const [status, setStatus] = useState<OnboardingTourStatus>(() => getOnboardingTourStatus());

  useEffect(() => {
    const handleCustom = (event: Event) => {
      const detail = event instanceof CustomEvent ? event.detail : null;

      if (detail === "completed" || detail === "skipped" || detail === "unseen") {
        setStatus(detail);
      } else {
        setStatus(getOnboardingTourStatus());
      }
    };

    const handleStorage = (event: StorageEvent) => {
      if (event.key === ONBOARDING_TOUR_STORAGE_KEY || event.key === null) {
        setStatus(getOnboardingTourStatus());
      }
    };

    window.addEventListener(ONBOARDING_TOUR_STATUS_EVENT, handleCustom);
    window.addEventListener("storage", handleStorage);

    return () => {
      window.removeEventListener(ONBOARDING_TOUR_STATUS_EVENT, handleCustom);
      window.removeEventListener("storage", handleStorage);
    };
  }, []);

  const updateStatus = useCallback((next: OnboardingTourOutcome) => {
    setOnboardingTourStatus(next);
    setStatus(next);
  }, []);

  return [status, updateStatus];
}
