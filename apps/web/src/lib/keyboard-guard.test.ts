import { describe, expect, it } from "vite-plus/test";
import { hasOpenModalOverlay, isEditableTarget, shouldBlockGlobalShortcut } from "./keyboard-guard";

describe("keyboard-guard", () => {
  it("blocks form controls and ARIA text inputs", () => {
    for (const tag of ["input", "textarea", "select"] as const) {
      const el = document.createElement(tag);
      document.body.appendChild(el);
      expect(isEditableTarget(el)).toBe(true);
      expect(shouldBlockGlobalShortcut(el)).toBe(true);
      el.remove();
    }

    for (const role of ["textbox", "searchbox", "combobox"] as const) {
      const el = document.createElement("div");
      el.setAttribute("role", role);
      document.body.appendChild(el);
      expect(isEditableTarget(el)).toBe(true);
      expect(shouldBlockGlobalShortcut(el)).toBe(true);
      el.remove();
    }

    const plainButton = document.createElement("button");
    document.body.appendChild(plainButton);
    expect(isEditableTarget(plainButton)).toBe(false);
    expect(shouldBlockGlobalShortcut(plainButton)).toBe(false);
    plainButton.remove();
  });

  it("handles contenteditable true/empty vs explicit false islands accurately", () => {
    const ceTrue = document.createElement("div");
    ceTrue.setAttribute("contenteditable", "true");
    document.body.appendChild(ceTrue);
    expect(isEditableTarget(ceTrue)).toBe(true);

    const ceEmpty = document.createElement("div");
    ceEmpty.setAttribute("contenteditable", "");
    document.body.appendChild(ceEmpty);
    expect(isEditableTarget(ceEmpty)).toBe(true);

    const ceFalseStandalone = document.createElement("div");
    ceFalseStandalone.setAttribute("contenteditable", "false");
    document.body.appendChild(ceFalseStandalone);
    expect(isEditableTarget(ceFalseStandalone)).toBe(false);

    const nestedIsland = document.createElement("span");
    nestedIsland.setAttribute("contenteditable", "false");
    ceTrue.appendChild(nestedIsland);
    expect(isEditableTarget(nestedIsland)).toBe(false);

    ceTrue.remove();
    ceEmpty.remove();
    ceFalseStandalone.remove();
  });

  it("blocks open modal overlays while ignoring hidden overlays and Base UI toasts", () => {
    const toastDialog = document.createElement("div");
    toastDialog.setAttribute("role", "dialog");
    toastDialog.setAttribute("data-slot", "toast");
    document.body.appendChild(toastDialog);
    expect(hasOpenModalOverlay()).toBe(false);
    expect(shouldBlockGlobalShortcut(document.body)).toBe(false);
    toastDialog.remove();

    const closedDialog = document.createElement("div");
    closedDialog.setAttribute("role", "dialog");
    closedDialog.setAttribute("data-closed", "");
    document.body.appendChild(closedDialog);
    expect(hasOpenModalOverlay()).toBe(false);
    closedDialog.remove();

    const openPopover = document.createElement("div");
    openPopover.setAttribute("data-slot", "popover-content");
    document.body.appendChild(openPopover);
    expect(hasOpenModalOverlay()).toBe(true);
    expect(shouldBlockGlobalShortcut(document.body)).toBe(true);
    openPopover.remove();

    const tourPopover = document.createElement("div");
    tourPopover.className = "driver-popover tuulik-tour-popover";
    document.body.appendChild(tourPopover);
    expect(hasOpenModalOverlay()).toBe(true);
    expect(shouldBlockGlobalShortcut(document.body)).toBe(true);
    tourPopover.remove();
  });
});
