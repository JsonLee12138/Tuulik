import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vite-plus/test";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ComposeMailDialog } from "@/components/workbench/compose-mail-dialog";
import { isImeComposingEvent } from "@/lib/ime";
import { BrowserMockTransport } from "@/services/transport/browser-mock-transport";
import { TransportProvider } from "@/services/transport/context";
import { Input } from "./input";
import { Textarea } from "./textarea";

describe("IME composing Enter guard on UI primitives", () => {
  it("[TC-009] Input and Textarea suppress Enter during IME composition without preventDefault", () => {
    const inputKeyDown = vi.fn();
    const textareaKeyDown = vi.fn();

    render(
      <div>
        <Input aria-label="ime-input" onKeyDown={inputKeyDown} />
        <Textarea aria-label="ime-textarea" onKeyDown={textareaKeyDown} />
      </div>,
    );

    const targets: Array<[HTMLElement, ReturnType<typeof vi.fn>]> = [
      [screen.getByLabelText("ime-input"), inputKeyDown],
      [screen.getByLabelText("ime-textarea"), textareaKeyDown],
    ];

    for (const [el, spy] of targets) {
      // 1. Standard isComposing: true Enter
      const evComposing = fireEvent.keyDown(el, { key: "Enter", isComposing: true });

      expect(evComposing).toBe(true); // not preventDefault'd
      expect(spy).not.toHaveBeenCalled();

      // 2. macOS WKWebView keyCode === 229 Enter
      const ev229 = fireEvent.keyDown(el, { key: "Enter", keyCode: 229 });

      expect(ev229).toBe(true);
      expect(spy).not.toHaveBeenCalled();

      // 3. Same-tick compositionstart -> compositionend -> Enter race
      fireEvent.compositionStart(el);
      fireEvent.compositionEnd(el);
      const evSameTick = fireEvent.keyDown(el, { key: "Enter", isComposing: false });

      expect(evSameTick).toBe(true);
      expect(spy).not.toHaveBeenCalled();

      // 4. Non-Enter keys still forward during composition
      fireEvent.keyDown(el, { key: "Escape", isComposing: true });

      expect(spy).toHaveBeenCalledTimes(1);
    }
  });

  it("[TC-009] Input and Textarea forward normal Enter after composition completes", async () => {
    const inputKeyDown = vi.fn();
    const textareaKeyDown = vi.fn();

    render(
      <div>
        <Input aria-label="ime-input-normal" onKeyDown={inputKeyDown} />
        <Textarea aria-label="ime-textarea-normal" onKeyDown={textareaKeyDown} />
      </div>,
    );

    const inputEl = screen.getByLabelText("ime-input-normal");
    const textareaEl = screen.getByLabelText("ime-textarea-normal");

    fireEvent.compositionStart(inputEl);
    fireEvent.compositionEnd(inputEl);
    fireEvent.compositionStart(textareaEl);
    fireEvent.compositionEnd(textareaEl);

    await Promise.resolve();
    await new Promise<void>((resolve) => {
      queueMicrotask(resolve);
    });

    fireEvent.keyDown(inputEl, { key: "Enter" });
    fireEvent.keyDown(textareaEl, { key: "Enter" });

    expect(inputKeyDown).toHaveBeenCalledTimes(1);
    expect(textareaKeyDown).toHaveBeenCalledTimes(1);
  });

  it("[TC-011] isImeComposingEvent covers native/React events and ComposeMailDialog ignores composing Enter", () => {
    expect(isImeComposingEvent({ isComposing: true })).toBe(true);
    expect(isImeComposingEvent({ keyCode: 229 })).toBe(true);
    expect(isImeComposingEvent({ nativeEvent: { isComposing: true } })).toBe(true);
    expect(isImeComposingEvent({ nativeEvent: { keyCode: 229 } })).toBe(true);
    expect(isImeComposingEvent({ isComposing: false, keyCode: 13 }, true)).toBe(true);
    expect(isImeComposingEvent({ isComposing: false, keyCode: 13 }, false)).toBe(false);

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const transport = new BrowserMockTransport();

    render(
      <QueryClientProvider client={queryClient}>
        <TransportProvider transport={transport}>
          <TooltipProvider>
            <ComposeMailDialog
              open={true}
              onOpenChange={() => {}}
              accounts={[
                {
                  id: "acc-1",
                  email: "me@example.com",
                  displayName: "Me",
                  providerId: "gmail",
                  authMode: "appPassword",
                  syncStatus: "idle",
                  lastSyncAt: null,
                },
              ]}
            />
          </TooltipProvider>
        </TransportProvider>
      </QueryClientProvider>,
    );

    const toInput = screen.getByLabelText(/收件人|To/i);
    fireEvent.change(toInput, { target: { value: "alice@example.com" } });

    fireEvent.keyDown(toInput, { key: "Enter", isComposing: true });
    fireEvent.keyDown(toInput, { key: "Enter", keyCode: 229 });

    expect(screen.queryByRole("button", { name: "Remove alice@example.com" })).toBeNull();
    expect(toInput).toHaveValue("alice@example.com");

    fireEvent.keyDown(toInput, { key: "Enter", isComposing: false });
    expect(screen.getByRole("button", { name: "Remove alice@example.com" })).toBeInTheDocument();
  });
});
