import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { MotionGlobalConfig } from "motion/react";
import { afterEach, vi } from "vitest";
import { applyDocumentLanguage, DEFAULT_LOCALE, i18n } from "@/lib/i18n";

MotionGlobalConfig.skipAnimations = true;

if (typeof navigator !== "undefined") {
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

if (typeof window !== "undefined" && !window.matchMedia) {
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

if (typeof globalThis.ResizeObserver === "undefined") {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver = ResizeObserverStub;
}

if (typeof globalThis.IntersectionObserver === "undefined") {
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
  globalThis.IntersectionObserver =
    IntersectionObserverStub as unknown as typeof IntersectionObserver;
}

if (typeof HTMLElement !== "undefined" && !HTMLElement.prototype.scrollIntoView) {
  HTMLElement.prototype.scrollIntoView = vi.fn();
}

if (typeof HTMLElement !== "undefined" && !HTMLElement.prototype.scrollTo) {
  HTMLElement.prototype.scrollTo = function scrollTo(
    optionsOrX?: ScrollToOptions | number,
    y?: number,
  ) {
    const nextTop =
      typeof optionsOrX === "number"
        ? (y ?? 0)
        : (optionsOrX?.top ?? this.scrollTop);
    this.scrollTop = nextTop;
    this.dispatchEvent(new Event("scroll"));
  };
}

if (typeof window !== "undefined") {
  window.scrollTo = vi.fn();
}

if (typeof Element !== "undefined" && !Element.prototype.getAnimations) {
  Element.prototype.getAnimations = () => [];
}

if (typeof Element !== "undefined" && !Element.prototype.animate) {
  Element.prototype.animate = () =>
    ({
      playState: "running",
      pause() {},
      play() {},
      cancel() {},
      finish() {},
      reverse() {},
      addEventListener() {},
      removeEventListener() {},
      finished: Promise.resolve(),
    }) as unknown as Animation;
}

if (typeof globalThis.SVGGeometryElement === "undefined" && typeof SVGElement !== "undefined") {
  globalThis.SVGGeometryElement = SVGElement as unknown as typeof SVGGeometryElement;
}

if (typeof globalThis.DOMMatrix === "undefined") {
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
  globalThis.DOMMatrix = DOMMatrixStub as unknown as typeof DOMMatrix;
}
