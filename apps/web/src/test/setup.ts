import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { MotionGlobalConfig } from "motion/react";
import { afterEach, vi } from "vite-plus/test";
import { applyDocumentLanguage, DEFAULT_LOCALE, i18n } from "@/lib/i18n";
import { isFunction, isNumber } from "@/lib/utils";

MotionGlobalConfig.skipAnimations = true;

if (globalThis.navigator !== undefined) {
  Object.defineProperty(navigator, "language", {
    configurable: true,
    value: DEFAULT_LOCALE,
  });
  Object.defineProperty(navigator, "languages", {
    configurable: true,
    value: [DEFAULT_LOCALE],
  });
}

applyDocumentLanguage(DEFAULT_LOCALE);

if (i18n.language !== DEFAULT_LOCALE) {
  void i18n.changeLanguage(DEFAULT_LOCALE);
}

afterEach(() => {
  cleanup();
  applyDocumentLanguage(DEFAULT_LOCALE);

  if (i18n.language !== DEFAULT_LOCALE) {
    void i18n.changeLanguage(DEFAULT_LOCALE);
  }
});

if (globalThis.window !== undefined && !window.matchMedia) {
  Object.defineProperty(window, "matchMedia", {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)",
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  });
}

if (globalThis.ResizeObserver === undefined) {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }

  globalThis.ResizeObserver = ResizeObserverStub;
}

if (globalThis.IntersectionObserver === undefined) {
  class IntersectionObserverStub {
    root = null;
    rootMargin = "0px";
    thresholds = [];
    observe() {}
    unobserve() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  }

  Object.defineProperty(globalThis, "IntersectionObserver", {
    configurable: true,
    writable: true,
    value: IntersectionObserverStub,
  });
}

if (globalThis.HTMLElement !== undefined) {
  if (!HTMLElement.prototype.scrollIntoView) {
    HTMLElement.prototype.scrollIntoView = vi.fn();
  }

  HTMLElement.prototype.scrollTo = function scrollTo(
    optionsOrX?: ScrollToOptions | number,
    y?: number,
  ) {
    const nextTop = isNumber(optionsOrX) ? (y ?? 0) : (optionsOrX?.top ?? this.scrollTop);
    this.scrollTop = nextTop;
    this.dispatchEvent(new Event("scroll"));
  };
}

if (globalThis.window !== undefined) {
  window.scrollTo = vi.fn();

  if (!isFunction(window.prompt)) {
    window.prompt = vi.fn(() => null);
  }
}

if (globalThis.Element !== undefined) {
  if (!Element.prototype.getAnimations) {
    Element.prototype.getAnimations = () => [];
  }

  Object.defineProperty(Element.prototype, "animate", {
    configurable: true,
    writable: true,
    value: () => ({
      playState: "running",
      pause() {},
      play() {},
      cancel() {},
      finish() {},
      reverse() {},
      addEventListener() {},
      removeEventListener() {},
      finished: Promise.resolve(),
    }),
  });

  const elementProto: { replaceWith: (this: Element, ...nodes: (Node | string)[]) => void } =
    Element.prototype;

  const originalReplaceWith = elementProto.replaceWith;

  elementProto.replaceWith = function replaceWith(...nodes: (Node | string)[]) {
    if (nodes.length === 1 && nodes[0] === this) {
      return;
    }

    originalReplaceWith.call(this, ...nodes);
  };
}

if (globalThis.SVGGeometryElement === undefined && globalThis.SVGElement !== undefined) {
  Object.defineProperty(globalThis, "SVGGeometryElement", {
    configurable: true,
    writable: true,
    value: SVGElement,
  });
}

class DOMMatrixStub {
  a = 1;
  b = 0;
  c = 0;
  d = 1;
  e = 0;
  f = 0;
  m41 = 0;
  m42 = 0;
}

Object.defineProperty(globalThis, "DOMMatrix", {
  configurable: true,
  writable: true,
  value: DOMMatrixStub,
});

if (isFunction(globalThis.WheelEvent)) {
  const OriginalWheelEvent = globalThis.WheelEvent;

  class PatchedWheelEvent extends OriginalWheelEvent {
    constructor(type: string, eventInitDict?: WheelEventInit) {
      super(type, eventInitDict);

      if (eventInitDict) {
        for (const key of ["ctrlKey", "metaKey", "shiftKey", "altKey"] as const) {
          if (eventInitDict[key] !== undefined) {
            Object.defineProperty(this, key, {
              configurable: true,
              value: Boolean(eventInitDict[key]),
            });
          }
        }
      }
    }
  }

  Object.defineProperty(globalThis, "WheelEvent", {
    configurable: true,
    writable: true,
    value: PatchedWheelEvent,
  });
}
