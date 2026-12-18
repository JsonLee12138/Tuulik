import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import {
  BREEZE_PULL_SOUND_STORAGE_KEY,
  isBreezePullSoundEnabled,
  playBreezeChimeSound,
  resetBreezeChimeAudioForTest,
  setBreezePullSoundEnabled,
} from "./breeze-chime-sound";

type MockAudioCtor = ReturnType<typeof createMockAudioContextClass>["MockAudioContext"];

type WindowAudioValue =
  | typeof window.AudioContext
  | MockAudioCtor
  | ReturnType<typeof vi.fn>
  | (() => void)
  | undefined;

function setWindowProp(key: "AudioContext" | "webkitAudioContext", value: WindowAudioValue) {
  if (value === undefined) {
    Reflect.deleteProperty(window, key);
  } else {
    Object.defineProperty(window, key, {
      configurable: true,
      writable: true,
      value,
    });
  }
}

function getWindowProp(key: "AudioContext" | "webkitAudioContext"): WindowAudioValue {
  const desc = Object.getOwnPropertyDescriptor(window, key);

  // SAFETY: Property descriptor value for AudioContext/webkitAudioContext matches WindowAudioValue in tests.
  return desc?.value as WindowAudioValue;
}

function createMockAudioContextClass() {
  const createdOscillators: Array<{
    type: string;
    frequency: { setValueAtTime: ReturnType<typeof vi.fn> };
    connect: ReturnType<typeof vi.fn>;
    start: ReturnType<typeof vi.fn>;
    stop: ReturnType<typeof vi.fn>;
  }> = [];

  const createdGains: Array<{
    gain: {
      setValueAtTime: ReturnType<typeof vi.fn>;
      exponentialRampToValueAtTime: ReturnType<typeof vi.fn>;
    };
    connect: ReturnType<typeof vi.fn>;
  }> = [];

  const instances: Array<{
    currentTime: number;
    state: string;
    resume: ReturnType<typeof vi.fn>;
  }> = [];

  class MockAudioContext {
    currentTime = 1.25;
    state = "running";
    destination = { kind: "destination" };
    resume = vi.fn().mockResolvedValue(undefined);

    constructor() {
      instances.push(this);
    }

    createOscillator() {
      const osc = {
        type: "sine",
        frequency: { setValueAtTime: vi.fn() },
        connect: vi.fn(),
        start: vi.fn(),
        stop: vi.fn(),
      };

      createdOscillators.push(osc);

      return osc;
    }

    createGain() {
      const gainNode = {
        gain: {
          setValueAtTime: vi.fn(),
          exponentialRampToValueAtTime: vi.fn(),
        },
        connect: vi.fn(),
      };

      createdGains.push(gainNode);

      return gainNode;
    }
  }

  return { MockAudioContext, instances, createdOscillators, createdGains };
}

describe("breeze-chime-sound", () => {
  const originalAudioContext = getWindowProp("AudioContext");
  const originalWebkitAudioContext = getWindowProp("webkitAudioContext");

  beforeEach(() => {
    window.localStorage.clear();
    resetBreezeChimeAudioForTest();
  });

  afterEach(() => {
    setWindowProp("AudioContext", originalAudioContext);
    setWindowProp("webkitAudioContext", originalWebkitAudioContext);
  });

  it("defaults to enabled and persists toggled preference in localStorage", () => {
    expect(isBreezePullSoundEnabled()).toBe(true);

    setBreezePullSoundEnabled(false);
    expect(window.localStorage.getItem(BREEZE_PULL_SOUND_STORAGE_KEY)).toBe("false");
    expect(isBreezePullSoundEnabled()).toBe(false);

    setBreezePullSoundEnabled(true);
    expect(window.localStorage.getItem(BREEZE_PULL_SOUND_STORAGE_KEY)).toBe("true");
    expect(isBreezePullSoundEnabled()).toBe(true);
  });

  it("plays gentle Web Audio chime when enabled and throttles rapid calls", () => {
    const mock = createMockAudioContextClass();
    setWindowProp("AudioContext", mock.MockAudioContext);

    const played = playBreezeChimeSound({ nowMs: 1000 });
    expect(played).toBe(true);
    expect(mock.instances).toHaveLength(1);
    expect(mock.createdOscillators.length).toBeGreaterThanOrEqual(3);
    expect(mock.createdGains.length).toBe(mock.createdOscillators.length);

    // Throttled within 400ms cooldown
    const throttled = playBreezeChimeSound({ nowMs: 1150 });
    expect(throttled).toBe(false);

    // Plays again after cooldown reusing existing AudioContext
    const replayed = playBreezeChimeSound({ nowMs: 1600 });
    expect(replayed).toBe(true);
    expect(mock.instances).toHaveLength(1);
  });

  it("does NOT construct AudioContext or emit sound when disabled", () => {
    const spyConstructor = vi.fn();
    setWindowProp("AudioContext", spyConstructor);

    setBreezePullSoundEnabled(false);
    const played = playBreezeChimeSound({ nowMs: 1000 });

    expect(played).toBe(false);
    expect(spyConstructor).not.toHaveBeenCalled();
  });

  it("degrades silently without throwing when AudioContext is unavailable or throws", () => {
    setWindowProp("AudioContext", undefined);
    setWindowProp("webkitAudioContext", undefined);

    expect(() => playBreezeChimeSound({ nowMs: 1000 })).not.toThrow();
    expect(playBreezeChimeSound({ nowMs: 1000 })).toBe(false);

    setWindowProp("AudioContext", function BlockedAudioContext() {
      throw new Error("AudioContext blocked");
    });

    expect(() => playBreezeChimeSound({ nowMs: 2000 })).not.toThrow();
    expect(playBreezeChimeSound({ nowMs: 2000 })).toBe(false);
  });

  it("recreates AudioContext cleanly if the cached instance was closed", () => {
    const mock = createMockAudioContextClass();
    setWindowProp("AudioContext", mock.MockAudioContext);

    expect(playBreezeChimeSound({ nowMs: 1000 })).toBe(true);
    expect(mock.instances).toHaveLength(1);

    mock.instances[0]!.state = "closed";
    expect(playBreezeChimeSound({ nowMs: 2000 })).toBe(true);
    expect(mock.instances).toHaveLength(2);
  });
});
