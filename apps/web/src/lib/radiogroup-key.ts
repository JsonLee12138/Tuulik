import type { KeyboardEvent } from "react";

/**
 * Handles WAI-ARIA APG arrow-key navigation (ArrowLeft/Right/Up/Down, Home, End)
 * and moves DOM focus across `[role="radio"]` children inside a radiogroup.
 */
export function handleRadioGroupKeyDown<T>(
  event: KeyboardEvent<HTMLDivElement>,
  values: ReadonlyArray<T>,
  currentIndex: number,
  onSelect: (value: T) => void,
): void {
  if (values.length === 0) {
    return;
  }
  const baseIndex = currentIndex >= 0 ? currentIndex : 0;
  let nextIndex: number | null = null;

  switch (event.key) {
    case "ArrowDown":
    case "ArrowRight":
      nextIndex = (baseIndex + 1) % values.length;
      break;
    case "ArrowUp":
    case "ArrowLeft":
      nextIndex = (baseIndex - 1 + values.length) % values.length;
      break;
    case "Home":
      nextIndex = 0;
      break;
    case "End":
      nextIndex = values.length - 1;
      break;
    default:
      return;
  }

  event.preventDefault();
  const nextValue = values[nextIndex];
  if (nextValue === undefined) {
    return;
  }
  onSelect(nextValue);

  const radios = event.currentTarget.querySelectorAll<HTMLButtonElement>(
    '[role="radio"]',
  );
  radios[nextIndex]?.focus();
}
