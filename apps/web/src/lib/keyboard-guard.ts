const NON_CE_EDITABLE_SELECTOR =
  'input, textarea, select, [role="textbox"], [role="searchbox"], [role="combobox"]';

const OPEN_STATES_SUFFIX = ':not([hidden]):not([aria-hidden="true"]):not([data-closed])';

const BLOCKING_DIALOG_OVERLAY_SELECTORS = [
  `[role="dialog"]:not([data-slot="toast"]):not(.driver-popover)${OPEN_STATES_SUFFIX}`,
  `[role="alertdialog"]:not([data-slot="toast"]):not(.driver-popover)${OPEN_STATES_SUFFIX}`,
  `[data-slot="dialog-content"]${OPEN_STATES_SUFFIX}`,
  `[data-slot="sheet-content"]${OPEN_STATES_SUFFIX}`,
];

const BLOCKING_DIALOG_OVERLAY_SELECTOR = BLOCKING_DIALOG_OVERLAY_SELECTORS.join(", ");

const NON_TOUR_OVERLAY_SELECTORS = [
  ...BLOCKING_DIALOG_OVERLAY_SELECTORS,
  `[data-slot="popover-content"]${OPEN_STATES_SUFFIX}`,
  `[role="menu"]${OPEN_STATES_SUFFIX}`,
  `[role="listbox"]${OPEN_STATES_SUFFIX}`,
];

const NON_TOUR_OVERLAY_SELECTOR = NON_TOUR_OVERLAY_SELECTORS.join(", ");

const OPEN_OVERLAY_SELECTOR = [
  ...NON_TOUR_OVERLAY_SELECTORS,
  `.driver-popover${OPEN_STATES_SUFFIX}`,
].join(", ");

/**
 * Checks whether an event target or element resides inside an editable form field
 * or active contenteditable region (respecting explicit `contenteditable="false"` islands).
 */
export function isEditableTarget(node: EventTarget | null): boolean {
  if (!(node instanceof HTMLElement)) {
    return false;
  }

  if (
    node instanceof HTMLInputElement ||
    node instanceof HTMLTextAreaElement ||
    node instanceof HTMLSelectElement
  ) {
    return true;
  }

  if (node.closest(NON_CE_EDITABLE_SELECTOR) !== null) {
    return true;
  }

  const contentEditableHost = node.closest("[contenteditable]");

  if (contentEditableHost) {
    const attrValue = (contentEditableHost.getAttribute("contenteditable") ?? "")
      .trim()
      .toLowerCase();

    return attrValue === "" || attrValue === "true" || attrValue === "plaintext-only";
  }

  return Boolean(node.isContentEditable);
}

/**
 * Returns true when any modal dialog, popover, sheet, menu, or listbox is currently open,
 * while ignoring non-modal Base UI toast notifications (`data-slot="toast"`).
 */
export function hasOpenModalOverlay(
  doc: Document | undefined = typeof document !== "undefined" ? document : undefined,
): boolean {
  if (!doc) {
    return false;
  }

  return doc.querySelector(OPEN_OVERLAY_SELECTOR) !== null;
}

/**
 * Returns true when any non-tour modal dialog, popover, sheet, menu, or listbox is open.
 * Excludes `.driver-popover` so the onboarding tour does not block itself during transitions.
 */
export function hasOpenNonTourModalOverlay(
  doc: Document | undefined = typeof document !== "undefined" ? document : undefined,
): boolean {
  if (!doc) {
    return false;
  }

  return doc.querySelector(NON_TOUR_OVERLAY_SELECTOR) !== null;
}

/**
 * Returns true only for blocking dialogs/alertdialogs/sheets (excluding inline
 * popover/select/listbox portals and toasts) so an interactive tour pauses only
 * when a true modal covers the workbench.
 */
export function hasOpenBlockingDialogOverlay(
  doc: Document | undefined = typeof document !== "undefined" ? document : undefined,
): boolean {
  if (!doc) {
    return false;
  }

  return doc.querySelector(BLOCKING_DIALOG_OVERLAY_SELECTOR) !== null;
}

/**
 * Shared guard for window-level keyboard shortcuts (`SettingsPage` Esc and Gmail actions).
 */
export function shouldBlockGlobalShortcut(
  target: EventTarget | null,
  doc: Document | undefined = typeof document !== "undefined" ? document : undefined,
): boolean {
  if (!doc) {
    return false;
  }

  return (
    hasOpenModalOverlay(doc) || isEditableTarget(target) || isEditableTarget(doc.activeElement)
  );
}
