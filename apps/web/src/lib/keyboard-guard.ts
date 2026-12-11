export const EDITABLE_ELEMENT_SELECTOR = [
  "input",
  "textarea",
  "select",
  '[contenteditable="true"]',
  '[contenteditable=""]',
  '[role="textbox"]',
  '[role="searchbox"]',
  '[role="combobox"]',
].join(", ");

const NON_CE_EDITABLE_SELECTOR =
  'input, textarea, select, [role="textbox"], [role="searchbox"], [role="combobox"]';

const OPEN_STATES_SUFFIX = ':not([hidden]):not([aria-hidden="true"]):not([data-closed])';

export const OPEN_OVERLAY_SELECTOR = [
  `[role="dialog"]:not([data-slot="toast"])${OPEN_STATES_SUFFIX}`,
  `[role="alertdialog"]:not([data-slot="toast"])${OPEN_STATES_SUFFIX}`,
  `[data-slot="dialog-content"]${OPEN_STATES_SUFFIX}`,
  `[data-slot="popover-content"]${OPEN_STATES_SUFFIX}`,
  `[data-slot="sheet-content"]${OPEN_STATES_SUFFIX}`,
  `[role="menu"]${OPEN_STATES_SUFFIX}`,
  `[role="listbox"]${OPEN_STATES_SUFFIX}`,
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
    const attrValue = (
      contentEditableHost.getAttribute("contenteditable") ?? ""
    )
      .trim()
      .toLowerCase();
    return (
      attrValue === "" ||
      attrValue === "true" ||
      attrValue === "plaintext-only"
    );
  }
  return Boolean(node.isContentEditable);
}

/**
 * Returns true when any modal dialog, popover, sheet, menu, or listbox is currently open,
 * while ignoring non-modal Base UI toast notifications (`data-slot="toast"`).
 */
export function hasOpenModalOverlay(doc: Document | undefined = typeof document !== "undefined" ? document : undefined): boolean {
  if (!doc) {
    return false;
  }
  return doc.querySelector(OPEN_OVERLAY_SELECTOR) !== null;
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
    hasOpenModalOverlay(doc) ||
    isEditableTarget(target) ||
    isEditableTarget(doc.activeElement)
  );
}
