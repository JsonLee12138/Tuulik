import { useCallback, useEffect, useState } from "react";
import type { TuulikTransport } from "@/services/transport";

export type ExternalLinkActionPreference = "ask" | "open" | "copy";

export const EVENT_EXTERNAL_LINK_REQUESTED = "tuulik://external-link-requested";

const EXTERNAL_LINK_PREF_STORAGE_KEY = "tuulik.externalLinkAction";
const EXTERNAL_LINK_PREF_EVENT = "tuulik:external-link-preference-changed";

type ExternalLinkListener = (url: string) => void;

const externalLinkListeners = new Set<ExternalLinkListener>();

export function requestExternalLinkAction(url: string): void {
  const trimmed = url.trim();
  if (!trimmed) {
    return;
  }
  for (const listener of externalLinkListeners) {
    listener(trimmed);
  }
}

export function subscribeExternalLinkRequested(
  listener: ExternalLinkListener,
): () => void {
  externalLinkListeners.add(listener);
  return () => {
    externalLinkListeners.delete(listener);
  };
}

export async function copyExternalLink(
  url: string,
  transport: TuulikTransport,
): Promise<void> {
  let browserError: unknown = null;
  if (
    typeof navigator !== "undefined" &&
    navigator.clipboard &&
    typeof navigator.clipboard.writeText === "function"
  ) {
    try {
      await navigator.clipboard.writeText(url);
      return;
    } catch (error) {
      browserError = error;
    }
  }
  if (transport.copyExternalUrl) {
    await transport.copyExternalUrl(url);
    return;
  }
  if (browserError instanceof Error) {
    throw browserError;
  }
  throw new Error("Clipboard unavailable");
}

export async function openExternalLink(
  url: string,
  transport: TuulikTransport,
): Promise<void> {
  if (transport.openExternalUrl) {
    await transport.openExternalUrl(url);
    return;
  }
  if (typeof window !== "undefined" && typeof window.open === "function") {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

function parsePreference(raw: string | null): ExternalLinkActionPreference {
  if (raw === "open" || raw === "copy" || raw === "ask") {
    return raw;
  }
  return "ask";
}

export function getExternalLinkActionPreference(): ExternalLinkActionPreference {
  if (typeof window === "undefined") {
    return "ask";
  }
  try {
    return parsePreference(
      window.localStorage.getItem(EXTERNAL_LINK_PREF_STORAGE_KEY),
    );
  } catch {
    return "ask";
  }
}

export function setExternalLinkActionPreference(
  preference: ExternalLinkActionPreference,
): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(EXTERNAL_LINK_PREF_STORAGE_KEY, preference);
    window.dispatchEvent(
      new CustomEvent<ExternalLinkActionPreference>(EXTERNAL_LINK_PREF_EVENT, {
        detail: preference,
      }),
    );
  } catch {
    // Ignore storage quota or restricted-context failures in headless tests.
  }
}

export function useExternalLinkActionPreference(): [
  ExternalLinkActionPreference,
  (preference: ExternalLinkActionPreference) => void,
] {
  const [preference, setPreference] = useState<ExternalLinkActionPreference>(
    () => getExternalLinkActionPreference(),
  );

  useEffect(() => {
    const handleCustom = (event: Event) => {
      const detail = (event as CustomEvent<ExternalLinkActionPreference>).detail;
      if (detail === "ask" || detail === "open" || detail === "copy") {
        setPreference(detail);
      } else {
        setPreference(getExternalLinkActionPreference());
      }
    };
    const handleStorage = (event: StorageEvent) => {
      if (event.key === EXTERNAL_LINK_PREF_STORAGE_KEY) {
        setPreference(getExternalLinkActionPreference());
      }
    };
    window.addEventListener(EXTERNAL_LINK_PREF_EVENT, handleCustom);
    window.addEventListener("storage", handleStorage);
    return () => {
      window.removeEventListener(EXTERNAL_LINK_PREF_EVENT, handleCustom);
      window.removeEventListener("storage", handleStorage);
    };
  }, []);

  const updatePreference = useCallback(
    (next: ExternalLinkActionPreference) => {
      setExternalLinkActionPreference(next);
      setPreference(next);
    },
    [],
  );

  return [preference, updatePreference];
}
