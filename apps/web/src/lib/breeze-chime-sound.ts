import { useCallback, useSyncExternalStore } from "react";

export const BREEZE_PULL_SOUND_STORAGE_KEY = "tuulik.breezePullSoundEnabled";
const BREEZE_SOUND_PREFERENCE_EVENT = "tuulik:breeze-pull-sound-change";
const CHIME_COOLDOWN_MS = 400;

export interface AudioParamLike {
  setValueAtTime: (value: number, startTime: number) => void;
  exponentialRampToValueAtTime: (value: number, endTime: number) => void;
  linearRampToValueAtTime?: (value: number, endTime: number) => void;
}

export interface OscillatorNodeLike {
  type: OscillatorType;
  frequency: AudioParamLike;
  connect: (destination: unknown) => void;
  start: (when?: number) => void;
  stop: (when?: number) => void;
}

export interface GainNodeLike {
  gain: AudioParamLike;
  connect: (destination: unknown) => void;
}

export interface AudioContextLike {
  currentTime: number;
  state?: AudioContextState | string;
  destination: unknown;
  resume?: () => Promise<void> | void;
  createOscillator: () => OscillatorNodeLike;
  createGain: () => GainNodeLike;
}

export type AudioContextConstructor = new () => AudioContextLike;

let sharedAudioContext: AudioContextLike | null = null;
let lastChimePlayedAt = -Infinity;

export function isBreezePullSoundEnabled(): boolean {
  if (typeof window === "undefined") {
    return true;
  }
  try {
    const raw = window.localStorage.getItem(BREEZE_PULL_SOUND_STORAGE_KEY);
    if (raw === null) {
      return true;
    }
    if (raw === "false" || raw === "0") {
      return false;
    }
    if (raw === "true" || raw === "1") {
      return true;
    }
    return true;
  } catch {
    return true;
  }
}

export function setBreezePullSoundEnabled(enabled: boolean): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(
      BREEZE_PULL_SOUND_STORAGE_KEY,
      enabled ? "true" : "false",
    );
  } catch {
    // Ignore restricted storage environments.
  }
  window.dispatchEvent(new Event(BREEZE_SOUND_PREFERENCE_EVENT));
}

function subscribeBreezePullSoundPreference(callback: () => void): () => void {
  if (typeof window === "undefined") {
    return () => {};
  }
  const onStorage = (event: StorageEvent) => {
    if (event.key === null || event.key === BREEZE_PULL_SOUND_STORAGE_KEY) {
      callback();
    }
  };
  window.addEventListener(BREEZE_SOUND_PREFERENCE_EVENT, callback);
  window.addEventListener("storage", onStorage);
  return () => {
    window.removeEventListener(BREEZE_SOUND_PREFERENCE_EVENT, callback);
    window.removeEventListener("storage", onStorage);
  };
}

export function useBreezePullSoundPreference(): readonly [
  boolean,
  (next: boolean) => void,
] {
  const enabled = useSyncExternalStore(
    subscribeBreezePullSoundPreference,
    isBreezePullSoundEnabled,
    () => true,
  );
  const update = useCallback((next: boolean) => {
    setBreezePullSoundEnabled(next);
  }, []);
  return [enabled, update] as const;
}

function getAudioContextConstructor(): AudioContextConstructor | null {
  if (typeof window === "undefined") {
    return null;
  }
  const win = window as unknown as {
    AudioContext?: AudioContextConstructor;
    webkitAudioContext?: AudioContextConstructor;
  };
  return win.AudioContext ?? win.webkitAudioContext ?? null;
}

export function resetBreezeChimeAudioForTest(): void {
  sharedAudioContext = null;
  lastChimePlayedAt = -Infinity;
}

// Pentatonic wind-chime partials: gentle high-register bell triad with mild harmonic shimmer.
const CHIME_NOTES: ReadonlyArray<{
  freqHz: number;
  harmonicHz: number;
  delaySec: number;
  durationSec: number;
  peakGain: number;
}> = [
  { freqHz: 1174.66, harmonicHz: 2349.32, delaySec: 0, durationSec: 0.42, peakGain: 0.035 },
  { freqHz: 1567.98, harmonicHz: 3135.96, delaySec: 0.075, durationSec: 0.48, peakGain: 0.03 },
  { freqHz: 2093.0, harmonicHz: 4186.01, delaySec: 0.16, durationSec: 0.56, peakGain: 0.024 },
];

export interface PlayBreezeChimeOptions {
  nowMs?: number;
  force?: boolean;
}

/**
 * Synthesizes a soft wind-chime chord via Web Audio API when enabled.
 * Never constructs an AudioContext when disabled, throttles rapid replays,
 * and silently degrades if AudioContext is unavailable or blocked by autoplay policy.
 */
export function playBreezeChimeSound(options: PlayBreezeChimeOptions = {}): boolean {
  if (!options.force && !isBreezePullSoundEnabled()) {
    return false;
  }

  const nowMs =
    options.nowMs ??
    (typeof performance !== "undefined" ? performance.now() : Date.now());
  if (nowMs - lastChimePlayedAt < CHIME_COOLDOWN_MS) {
    return false;
  }

  const AudioCtx = getAudioContextConstructor();
  if (!AudioCtx) {
    return false;
  }

  try {
    const ctx =
      sharedAudioContext && sharedAudioContext.state !== "closed"
        ? sharedAudioContext
        : new AudioCtx();
    sharedAudioContext = ctx;

    if (ctx.state === "suspended" && typeof ctx.resume === "function") {
      try {
        void Promise.resolve(ctx.resume()).catch(() => {});
      } catch {
        // Ignore autoplay policy rejections.
      }
    }

    const baseTime = Number.isFinite(ctx.currentTime) ? ctx.currentTime : 0;
    lastChimePlayedAt = nowMs;

    for (const note of CHIME_NOTES) {
      const startAt = baseTime + note.delaySec;
      const stopAt = startAt + note.durationSec;

      const fundamental = ctx.createOscillator();
      const fundamentalGain = ctx.createGain();
      fundamental.type = "sine";
      fundamental.frequency.setValueAtTime(note.freqHz, startAt);

      fundamentalGain.gain.setValueAtTime(0.0001, startAt);
      fundamentalGain.gain.exponentialRampToValueAtTime(
        note.peakGain,
        startAt + 0.015,
      );
      fundamentalGain.gain.exponentialRampToValueAtTime(0.0001, stopAt);

      fundamental.connect(fundamentalGain);
      fundamentalGain.connect(ctx.destination);
      fundamental.start(startAt);
      fundamental.stop(stopAt + 0.02);

      // Gentle upper overtone for crystalline bell timbre at 1/4 amplitude.
      const overtone = ctx.createOscillator();
      const overtoneGain = ctx.createGain();
      overtone.type = "sine";
      overtone.frequency.setValueAtTime(note.harmonicHz, startAt);

      overtoneGain.gain.setValueAtTime(0.0001, startAt);
      overtoneGain.gain.exponentialRampToValueAtTime(
        note.peakGain * 0.25,
        startAt + 0.01,
      );
      overtoneGain.gain.exponentialRampToValueAtTime(
        0.0001,
        startAt + note.durationSec * 0.65,
      );

      overtone.connect(overtoneGain);
      overtoneGain.connect(ctx.destination);
      overtone.start(startAt);
      overtone.stop(startAt + note.durationSec * 0.65 + 0.02);
    }

    return true;
  } catch {
    return false;
  }
}
