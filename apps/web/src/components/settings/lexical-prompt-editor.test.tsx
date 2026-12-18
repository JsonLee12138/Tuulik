import { createRef } from "react";
import { QueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeAll, describe, expect, it, vi } from "vite-plus/test";
import { AppProviders } from "@/components/providers";
import { BrowserMockTransport } from "@/services/transport";
import { estimateProfileTokens } from "@/components/workbench/lexical/editor-theme";
import { LexicalPromptEditor, type LexicalPromptEditorHandle } from "./lexical-prompt-editor";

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

function renderPromptEditor(props: Partial<React.ComponentProps<typeof LexicalPromptEditor>> = {}) {
  const editorRef = createRef<LexicalPromptEditorHandle>();

  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });

  const result = render(
    <AppProviders
      queryClient={queryClient}
      transport={new BrowserMockTransport()}
      defaultThemePreference="light"
    >
      <LexicalPromptEditor
        editorKey={props.editorKey ?? "prompt-test"}
        editorRef={props.editorRef ?? editorRef}
        initialMarkdown={props.initialMarkdown}
        placeholder={props.placeholder ?? "输入偏好规则..."}
        ariaLabel={props.ariaLabel ?? "编辑月度用户偏好画像"}
        disabled={props.disabled}
        onChange={props.onChange}
        onEdit={props.onEdit}
        onSubmitShortcut={props.onSubmitShortcut}
      />
    </AppProviders>,
  );

  return { ...result, editorRef: props.editorRef ?? editorRef };
}

describe("LexicalPromptEditor", () => {
  it("estimates tokens matching Rust formula for ASCII, CJK, and mixed text", () => {
    expect(estimateProfileTokens("")).toBe(0);
    expect(estimateProfileTokens("abcd")).toBe(1);
    expect(estimateProfileTokens("abcde")).toBe(2);
    expect(estimateProfileTokens("中文")).toBe(4);
    // "no_reply" (8 ASCII -> 2 tokens) + "银行" (2 CJK -> 4 tokens) = 6 tokens
    expect(estimateProfileTokens("no_reply银行")).toBe(6);
  });

  it("suppresses initial hydration onChange, preserves underscores literally, and hides email-only toolbar controls", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    const onEdit = vi.fn();

    const initialMarkdown = [
      "## 分类偏好",
      "",
      "- **银行账单**：来自 `no_reply_alert@foo_bar.com` 的账单归入 finance",
      "- 促销归入 promo",
    ].join("\n");

    const { editorRef } = renderPromptEditor({
      initialMarkdown,
      onChange,
      onEdit,
    });

    await waitFor(() => {
      const md = editorRef.current?.getMarkdown() ?? "";
      expect(md).toContain("## 分类偏好");
      expect(md).toContain("no_reply_alert@foo_bar.com");
      expect(md).toContain("**银行账单**");
    });

    // Hydration must NOT fire onChange / onEdit.
    expect(onChange).not.toHaveBeenCalled();
    expect(onEdit).not.toHaveBeenCalled();

    // Prompt mode exposes Markdown controls and hides link/table/checklist/HR/alignment.
    expect(screen.getByRole("button", { name: "加粗" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "无序列表" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "引用" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "插入/编辑链接" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "插入表格 (3×3)" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "待办清单" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "分割线" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "下划线" })).not.toBeInTheDocument();

    // Editing triggers onChange with updated Markdown.
    const editable = screen.getByRole("textbox", { name: "编辑月度用户偏好画像" });
    await act(async () => {
      await user.click(editable);
      await user.keyboard(" test_underscore");
    });

    await waitFor(() => {
      expect(onEdit).toHaveBeenCalled();
      expect(onChange).toHaveBeenCalled();
      expect(editorRef.current?.getMarkdown()).toContain("test_underscore");
    });
  });
});
