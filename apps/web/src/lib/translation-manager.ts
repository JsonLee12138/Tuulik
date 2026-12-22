import { useSyncExternalStore } from "react";
import type { MessageTranslation, TuulikTransport } from "@/services/transport";

const MAX_CONCURRENT_TRANSLATIONS = 3;
const MAX_CACHED_SCOPES = 200;

export interface ScopeTranslationState {
  scopeKey: string;
  targetLang: string;
  byMessageId: Record<string, MessageTranslation>;
  showTranslated: boolean;
  progress: { done: number; total: number } | null;
  runToken: number;
  userHidTranslation: boolean;
}

const scopes = new Map<string, ScopeTranslationState>();
const listeners = new Set<() => void>();
let nextRunToken = 1;

function emit(): void {
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);

  return () => {
    listeners.delete(listener);
  };
}

function evictIdleScopes(): void {
  if (scopes.size <= MAX_CACHED_SCOPES) {
    return;
  }

  for (const [key, entry] of scopes) {
    if (scopes.size <= MAX_CACHED_SCOPES) {
      break;
    }

    if (entry.progress === null) {
      scopes.delete(key);
    }
  }
}

function setScopeEntry(scopeKey: string, next: ScopeTranslationState): void {
  scopes.delete(scopeKey);
  scopes.set(scopeKey, next);
  evictIdleScopes();
  emit();
}

export function useScopeTranslation(scopeKey: string | null): ScopeTranslationState | null {
  return useSyncExternalStore(
    subscribe,
    () => (scopeKey ? (scopes.get(scopeKey) ?? null) : null),
    () => null,
  );
}

export function setScopeShowTranslated(scopeKey: string, showTranslated: boolean): void {
  const existing = scopes.get(scopeKey);

  if (!existing) {
    return;
  }

  setScopeEntry(scopeKey, {
    ...existing,
    showTranslated,
    userHidTranslation: !showTranslated,
  });
}

export interface StartScopeTranslationParams {
  transport: TuulikTransport;
  scopeKey: string;
  messageIds: readonly string[];
  targetLang: string;
  force: boolean;
  fallbackErrorMessage: string;
  onError?: (message: string) => void;
}

export function startScopeTranslation({
  transport,
  scopeKey,
  messageIds,
  targetLang,
  force,
  fallbackErrorMessage,
  onError,
}: StartScopeTranslationParams): void {
  if (!transport.translateMessage || messageIds.length === 0) {
    return;
  }

  const existing = scopes.get(scopeKey);

  if (existing && existing.progress !== null && existing.targetLang === targetLang && !force) {
    return;
  }

  const translateMessage = transport.translateMessage.bind(transport);
  const myToken = nextRunToken;
  nextRunToken += 1;

  const baseTranslations =
    existing && existing.targetLang === targetLang && !force ? { ...existing.byMessageId } : {};

  setScopeEntry(scopeKey, {
    scopeKey,
    targetLang,
    byMessageId: baseTranslations,
    showTranslated: Object.keys(baseTranslations).length > 0,
    progress: { done: 0, total: messageIds.length },
    runToken: myToken,
    userHidTranslation: false,
  });

  const runWorkers = async (): Promise<void> => {
    let nextIdx = 0;
    let doneCount = 0;
    let firstErrorMessage: string | null = null;
    const workerCount = Math.min(MAX_CONCURRENT_TRANSLATIONS, messageIds.length);

    const workers = Array.from({ length: workerCount }, async () => {
      while (nextIdx < messageIds.length) {
        const currentIdx = nextIdx;
        nextIdx += 1;
        const id = messageIds[currentIdx];

        if (!id) {
          continue;
        }

        try {
          const res = await translateMessage({ messageId: id, targetLang, force });
          const current = scopes.get(scopeKey);

          if (current?.runToken === myToken) {
            const nextByMessageId = { ...current.byMessageId, [id]: res };
            doneCount += 1;
            setScopeEntry(scopeKey, {
              ...current,
              byMessageId: nextByMessageId,
              showTranslated: current.userHidTranslation ? false : true,
              progress: { done: doneCount, total: messageIds.length },
            });
          }
        } catch (err) {
          if (!firstErrorMessage) {
            firstErrorMessage = err instanceof Error ? err.message : fallbackErrorMessage;
          }

          const current = scopes.get(scopeKey);

          if (current?.runToken === myToken) {
            doneCount += 1;
            setScopeEntry(scopeKey, {
              ...current,
              progress: { done: doneCount, total: messageIds.length },
            });
          }
        }
      }
    });

    await Promise.all(workers);

    const latest = scopes.get(scopeKey);

    if (latest?.runToken === myToken) {
      setScopeEntry(scopeKey, {
        ...latest,
        progress: null,
      });
    }

    if (firstErrorMessage) {
      onError?.(firstErrorMessage);
    }
  };

  void runWorkers();
}
