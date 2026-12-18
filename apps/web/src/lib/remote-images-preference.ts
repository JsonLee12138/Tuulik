import { useCallback, useEffect, useState } from "react";
import { isBoolean } from "@/lib/utils";

const AUTO_LOAD_REMOTE_IMAGES_STORAGE_KEY = "tuulik.autoLoadRemoteImages";
const REMOTE_IMAGES_PREF_EVENT = "tuulik:remote-images-preference-changed";

function getAutoLoadRemoteImages(): boolean {
  if (typeof window === "undefined") {
    return true;
  }

  try {
    const raw = window.localStorage.getItem(AUTO_LOAD_REMOTE_IMAGES_STORAGE_KEY);

    if (raw === "false" || raw === "0") {
      return false;
    }

    return true;
  } catch {
    return true;
  }
}

export function setAutoLoadRemoteImages(enabled: boolean): void {
  if (typeof window === "undefined") {
    return;
  }

  try {
    window.localStorage.setItem(AUTO_LOAD_REMOTE_IMAGES_STORAGE_KEY, enabled ? "true" : "false");
    window.dispatchEvent(new CustomEvent<boolean>(REMOTE_IMAGES_PREF_EVENT, { detail: enabled }));
  } catch {
    // Ignore storage quota or restricted-context failures in headless tests.
  }
}

export function useAutoLoadRemoteImages(): [boolean, (enabled: boolean) => void] {
  const [enabled, setEnabled] = useState<boolean>(() => getAutoLoadRemoteImages());

  useEffect(() => {
    const handleCustom = (event: Event) => {
      const detail = event instanceof CustomEvent ? event.detail : null;

      if (isBoolean(detail)) {
        setEnabled(detail);
      } else {
        setEnabled(getAutoLoadRemoteImages());
      }
    };

    const handleStorage = (event: StorageEvent) => {
      if (event.key === AUTO_LOAD_REMOTE_IMAGES_STORAGE_KEY) {
        setEnabled(getAutoLoadRemoteImages());
      }
    };

    window.addEventListener(REMOTE_IMAGES_PREF_EVENT, handleCustom);
    window.addEventListener("storage", handleStorage);

    return () => {
      window.removeEventListener(REMOTE_IMAGES_PREF_EVENT, handleCustom);
      window.removeEventListener("storage", handleStorage);
    };
  }, []);

  const updatePreference = useCallback((next: boolean) => {
    setAutoLoadRemoteImages(next);
    setEnabled(next);
  }, []);

  return [enabled, updatePreference];
}
