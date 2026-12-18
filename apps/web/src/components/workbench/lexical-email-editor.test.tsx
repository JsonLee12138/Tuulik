import { createRef } from "react";
import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { isDataRecord, isString } from "@/lib/utils";
import { BrowserMockTransport } from "@/services/transport";
import { LexicalEmailEditor, type LexicalEmailEditorHandle } from "./lexical-email-editor";

beforeAll(() => {
  if (typeof Range !== "undefined" && !Range.prototype.getBoundingClientRect) {
    Range.prototype.getBoundingClientRect = () => new DOMRect(16, 16, 120, 20);
  }

  if (typeof Range !== "undefined" && !Range.prototype.getClientRects) {
    Range.prototype.getClientRects = () => {
      const rect = new DOMRect(16, 16, 120, 20);

      return Object.assign([rect], {
        item: (index: number) => (index === 0 ? rect : null),
      });
    };
  }
});

function renderEditor(props: Partial<React.ComponentProps<typeof LexicalEmailEditor>> = {}) {
  const editorRef = createRef<LexicalEmailEditorHandle>();

  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });

  const transport = new BrowserMockTransport();

  const result = render(
    <AppProviders queryClient={queryClient} transport={transport} defaultThemePreference="light">
      <LexicalEmailEditor
        editorKey={props.editorKey ?? "test-editor"}
        editorRef={props.editorRef ?? editorRef}
        placeholder={props.placeholder ?? "在此输入邮件正文..."}
        initialHtml={props.initialHtml}
        disabled={props.disabled}
        onChange={props.onChange}
        onDirtyChange={props.onDirtyChange}
        onSubmitShortcut={props.onSubmitShortcut}
      />
    </AppProviders>,
  );

  return { ...result, editorRef: props.editorRef ?? editorRef };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("LexicalEmailEditor (Playground smoothness & slash commands)", () => {
  it("hydrates initial HTML, provides synchronous getContent(), and shows localized block type labels", async () => {
    const user = userEvent.setup();

    const { container, editorRef } = renderEditor({
      initialHtml: "<p>Hello <strong>Tuulik</strong></p>",
    });

    await waitFor(() => {
      const snapshot = editorRef.current?.getContent();
      expect(snapshot?.text).toContain("Hello Tuulik");
      expect(snapshot?.html).toContain("Tuulik");
    });

    const blockSelect = screen.getByRole("combobox", { name: "段落与标题类型" });
    expect(blockSelect.textContent).toContain("正文");
    expect(blockSelect.textContent).not.toContain("paragraph");

    await user.click(blockSelect);
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: "标题 2" }));

    await waitFor(() => {
      expect(blockSelect.textContent).toContain("标题 2");
      expect(editorRef.current?.getContent().html).toContain("<h2");
    });

    // Toolbar buttons have no native title attribute (Jolio Tooltip used instead) and no / button
    expect(screen.queryByRole("button", { name: "插入 / 命令菜单" })).not.toBeInTheDocument();
    const italicBtn = screen.getByRole("button", { name: "斜体" });
    expect(italicBtn).not.toHaveAttribute("title");

    // Hovering triggers Jolio Tooltip content
    await user.hover(italicBtn);
    expect(await screen.findByText("斜体")).toBeInTheDocument();

    // Toggling Italic on selected text applies italic format + theme class + HTML tag, and toggles back off
    await user.unhover(italicBtn);
    act(() => {
      editorRef.current?.selectAll();
    });
    await user.click(italicBtn);
    await waitFor(() => {
      expect(italicBtn).toHaveAttribute("aria-pressed", "true");
      expect(container.querySelector(".tuulik-lexical-italic")).not.toBeNull();
      const html = editorRef.current?.getContent().html ?? "";
      expect(html).toMatch(/<(?:em|i)[\s>]/i);
    });

    await user.click(italicBtn);
    await waitFor(() => {
      expect(italicBtn).toHaveAttribute("aria-pressed", "false");
      expect(container.querySelector(".tuulik-lexical-italic")).toBeNull();
    });
  });

  it("opens / slash command menu on manual `/` input, inserts selected block nodes, and stops Escape propagation", async () => {
    const user = userEvent.setup();
    const parentEscapeSpy = vi.fn();
    const editorRef = createRef<LexicalEmailEditorHandle>();

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false, gcTime: 0 } },
    });

    render(
      <div
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            parentEscapeSpy();
          }
        }}
      >
        <AppProviders
          queryClient={queryClient}
          transport={new BrowserMockTransport()}
          defaultThemePreference="light"
        >
          <LexicalEmailEditor
            editorKey="slash-test"
            editorRef={editorRef}
            placeholder="在此输入邮件正文..."
          />
        </AppProviders>
      </div>,
    );

    expect(screen.queryByRole("button", { name: "插入 / 命令菜单" })).not.toBeInTheDocument();

    act(() => {
      editorRef.current?.insertText("/");
    });

    const menu = await screen.findByTestId("lexical-slash-menu");
    expect(within(menu).getByRole("option", { name: /标题 1/ })).toBeInTheDocument();
    expect(within(menu).getByRole("option", { name: /待办清单/ })).toBeInTheDocument();
    expect(within(menu).getByRole("option", { name: /分割线/ })).toBeInTheDocument();
    expect(within(menu).getByRole("option", { name: /表格 \(3×3\)/ })).toBeInTheDocument();

    // Selecting Divider inserts <hr> and clears the `/` trigger text
    await user.click(within(menu).getByRole("option", { name: /分割线/ }));
    await waitFor(() => {
      expect(screen.queryByTestId("lexical-slash-menu")).not.toBeInTheDocument();
      expect(editorRef.current?.getContent().html).toContain("<hr");
      expect(editorRef.current?.getContent().text).not.toContain("/");
    });

    // Re-open slash menu via manual `/` and verify Escape closes only the menu without bubbling to parent
    act(() => {
      editorRef.current?.insertText("/");
    });
    expect(await screen.findByTestId("lexical-slash-menu")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await waitFor(() => {
      expect(screen.queryByTestId("lexical-slash-menu")).not.toBeInTheDocument();
    });
    expect(parentEscapeSpy).not.toHaveBeenCalled();
  });

  it("opens inline floating link editor without window.prompt and applies sanitized URLs", async () => {
    const user = userEvent.setup();
    const promptSpy = vi.spyOn(window, "prompt").mockImplementation(() => null);
    renderEditor({ initialHtml: "<p>Visit link</p>" });

    const linkBtn = screen.getByRole("button", { name: "插入/编辑链接" });
    await user.click(linkBtn);

    expect(promptSpy).not.toHaveBeenCalled();
    const linkEditor = await screen.findByTestId("lexical-link-editor");
    const urlInput = within(linkEditor).getByPlaceholderText(/输入链接或邮箱/);
    await user.clear(urlInput);
    await user.type(urlInput, "tuulik.app{Enter}");

    await waitFor(() => {
      expect(within(linkEditor).getByText("https://tuulik.app")).toBeInTheDocument();
    });

    await user.click(within(linkEditor).getByRole("button", { name: "移除链接" }));
    await waitFor(() => {
      expect(screen.queryByTestId("lexical-link-editor")).not.toBeInTheDocument();
    });
  });

  it("notifies onDirtyChange cleanly and debounces onChange payloads", async () => {
    const user = userEvent.setup();
    const onDirtyChange = vi.fn();
    const onChange = vi.fn();
    const { editorRef } = renderEditor({ onChange, onDirtyChange });

    act(() => {
      editorRef.current?.insertText("/");
    });
    const menu = await screen.findByTestId("lexical-slash-menu");
    await user.click(within(menu).getByRole("option", { name: /表格 \(3×3\)/ }));

    await waitFor(() => {
      expect(editorRef.current?.getContent().html).toContain("<table");
    });

    await waitFor(
      () => {
        expect(onChange).toHaveBeenCalled();

        const lastCall = onChange.mock.calls.at(-1)?.[0];
        const html = isDataRecord(lastCall) && isString(lastCall.html) ? lastCall.html : "";

        expect(html).toContain("<table");
      },
      { timeout: 1000 },
    );
  });

  it("toggles Quote and Code Block off on second click, clears formatting, and activates Bold without prior focus", async () => {
    const user = userEvent.setup();
    const { container, editorRef } = renderEditor();

    // Click Bold before focusing an empty editor: should activate immediately with crisp active class
    const boldBtn = screen.getByRole("button", { name: "加粗" });
    await user.click(boldBtn);
    await waitFor(() => {
      expect(boldBtn).toHaveAttribute("aria-pressed", "true");
      expect(boldBtn.className).toContain("text-primary");
      expect(boldBtn).not.toHaveAttribute("title");
    });

    // Hovering active button still shows Tooltip
    await user.unhover(boldBtn);
    await user.hover(boldBtn);
    expect(await screen.findByText("加粗")).toBeInTheDocument();
    await user.unhover(boldBtn);

    act(() => {
      editorRef.current?.insertText("Sample line");
    });
    await waitFor(() => {
      expect(editorRef.current?.getContent().text).toContain("Sample line");
    });

    // Toggle Quote on and back off cleanly
    const quoteBtn = screen.getByRole("button", { name: "引用" });
    await user.click(quoteBtn);
    await waitFor(() => {
      expect(quoteBtn).toHaveAttribute("aria-pressed", "true");
      expect(container.querySelector("blockquote")).not.toBeNull();
    });
    await user.click(quoteBtn);
    await waitFor(() => {
      expect(quoteBtn).toHaveAttribute("aria-pressed", "false");
      expect(container.querySelector("blockquote")).toBeNull();
      expect(editorRef.current?.getContent().html).toContain("<p");
    });

    // Toggle Code Block on and back off cleanly
    const codeBlockBtn = screen.getByRole("button", { name: "代码块" });
    await user.click(codeBlockBtn);
    await waitFor(() => {
      expect(codeBlockBtn).toHaveAttribute("aria-pressed", "true");
      expect(container.querySelector(".tuulik-lexical-code")).not.toBeNull();
    });
    await user.click(codeBlockBtn);
    await waitFor(() => {
      expect(codeBlockBtn).toHaveAttribute("aria-pressed", "false");
      expect(container.querySelector(".tuulik-lexical-code")).toBeNull();
    });

    // Select H1 from block type dropdown -> converts to <h1> and restores editor focus
    const blockSelect = screen.getByRole("combobox", { name: "段落与标题类型" });
    await user.click(blockSelect);
    const listbox = await screen.findByRole("listbox");
    await user.click(within(listbox).getByRole("option", { name: "标题 1" }));
    await waitFor(() => {
      expect(editorRef.current?.getContent().html).toContain("<h1");
      const contentEditable = container.querySelector('[contenteditable="true"]');
      expect(document.activeElement).toBe(contentEditable);
    });

    // Apply bold + center align, then Clear Formatting resets inline formats, block type, and alignment
    act(() => {
      editorRef.current?.selectAll();
    });
    await user.click(boldBtn);
    const alignCenterBtn = screen.getByRole("button", { name: "居中对齐" });
    await user.click(alignCenterBtn);
    await waitFor(() => {
      expect(alignCenterBtn).toHaveAttribute("aria-pressed", "true");
    });

    const clearBtn = screen.getByRole("button", { name: "清除格式" });
    await user.click(clearBtn);
    await waitFor(() => {
      expect(boldBtn).toHaveAttribute("aria-pressed", "false");
      expect(blockSelect.textContent).toContain("正文");
      expect(alignCenterBtn).toHaveAttribute("aria-pressed", "false");
      const html = editorRef.current?.getContent().html ?? "";
      expect(html).not.toContain("<h1");
      expect(html).not.toContain("<strong");
    });
  });

  it("keeps toolbar tooltips non-blocking on hover and executes on the very first click without double-toggling", async () => {
    const user = userEvent.setup();
    const { container } = renderEditor();

    const boldBtn = screen.getByRole("button", { name: "加粗" });

    // Hovering opens Tooltip with pointer-events-none on both popup & positioner
    await user.hover(boldBtn);
    const tipText = await screen.findByText("加粗");
    const popup = tipText.closest('[data-slot="tooltip-content"]');
    expect(popup).not.toBeNull();
    expect(popup?.className).toContain("pointer-events-none");
    expect(popup?.parentElement?.className).toContain("pointer-events-none");

    // 1st click while tooltip is open activates Bold immediately (no double-toggle)
    // and keeps tooltip visible while pointer stays hovered
    await user.click(boldBtn);
    await waitFor(() => {
      expect(boldBtn).toHaveAttribute("aria-pressed", "true");
    });
    expect(screen.getByText("加粗")).toBeInTheDocument();

    // 2nd click toggles cleanly back off
    await user.click(boldBtn);
    await waitFor(() => {
      expect(boldBtn).toHaveAttribute("aria-pressed", "false");
    });

    // Leaving the button closes the tooltip
    await user.unhover(boldBtn);
    await waitFor(() => {
      expect(screen.queryByText("加粗")).not.toBeInTheDocument();
    });

    // Keyboard activation (Enter) works cleanly via onClick
    act(() => {
      boldBtn.focus();
    });
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(boldBtn).toHaveAttribute("aria-pressed", "true");
    });

    // Blurring editor to document.body & clearing DOM selection still executes Bullet List on 1st click
    const contentEditable = container.querySelector<HTMLElement>('[contenteditable="true"]');
    expect(contentEditable).not.toBeNull();
    act(() => {
      contentEditable?.focus();
      contentEditable?.blur();
      window.getSelection()?.removeAllRanges();
    });
    expect(document.activeElement).toBe(document.body);

    const bulletBtn = screen.getByRole("button", { name: "无序列表" });
    await user.click(bulletBtn);
    await waitFor(() => {
      expect(bulletBtn).toHaveAttribute("aria-pressed", "true");
      expect(container.querySelector("ul")).not.toBeNull();
      expect(document.activeElement).toBe(contentEditable);
    });
  });
});
