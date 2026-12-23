import type * as React from "react";

interface KeyboardEventLike {
  isComposing?: boolean;
  keyCode?: number;
  nativeEvent?: {
    isComposing?: boolean;
    keyCode?: number;
  };
}

/**
 * Returns `true` when a keyboard event belongs to an active IME composition
 * session, covering standard `isComposing`, macOS WKWebView `keyCode === 229`,
 * and an optional ref-tracked `compositionstart`/`compositionend` flag.
 */
export function isImeComposingEvent(event: KeyboardEventLike, composingFlag = false): boolean {
  if (composingFlag) {
    return true;
  }

  const native = event.nativeEvent;

  if (native) {
    if (native.isComposing || native.keyCode === 229) {
      return true;
    }
  }

  return Boolean(event.isComposing) || event.keyCode === 229;
}

export interface ImeCompositionHandlers<T extends HTMLElement> {
  onCompositionStart: React.CompositionEventHandler<T>;
  onCompositionEnd: React.CompositionEventHandler<T>;
  onKeyDown: React.KeyboardEventHandler<T>;
}

/**
 * Wraps `onKeyDown`/`onCompositionStart`/`onCompositionEnd` so Enter keys
 * pressed during IME composition never trigger business handlers (and never
 * call `preventDefault`, allowing candidate commit to complete normally).
 */
export function createImeCompositionHandlers<T extends HTMLElement>(options: {
  isComposingRef: React.RefObject<boolean>;
  onCompositionStart?: React.CompositionEventHandler<T>;
  onCompositionEnd?: React.CompositionEventHandler<T>;
  onKeyDown?: React.KeyboardEventHandler<T>;
}): ImeCompositionHandlers<T> {
  return {
    onCompositionStart: (event) => {
      options.isComposingRef.current = true;
      options.onCompositionStart?.(event);
    },
    onCompositionEnd: (event) => {
      options.onCompositionEnd?.(event);
      queueMicrotask(() => {
        options.isComposingRef.current = false;
      });
    },
    onKeyDown: (event) => {
      if (event.key === "Enter" && isImeComposingEvent(event, options.isComposingRef.current)) {
        return;
      }

      options.onKeyDown?.(event);
    },
  };
}
