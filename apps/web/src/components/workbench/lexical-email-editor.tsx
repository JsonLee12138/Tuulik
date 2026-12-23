import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type RefObject,
} from "react";
import { $generateHtmlFromNodes, $generateNodesFromDOM } from "@lexical/html";
import { AutoLinkPlugin } from "@lexical/react/LexicalAutoLinkPlugin";
import { isImeComposingEvent } from "@/lib/ime";
import { CheckListPlugin } from "@lexical/react/LexicalCheckListPlugin";
import { ClickableLinkPlugin } from "@lexical/react/LexicalClickableLinkPlugin";
import { LexicalComposer } from "@lexical/react/LexicalComposer";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { ContentEditable } from "@lexical/react/LexicalContentEditable";
import { LexicalErrorBoundary } from "@lexical/react/LexicalErrorBoundary";
import { HistoryPlugin } from "@lexical/react/LexicalHistoryPlugin";
import { HorizontalRulePlugin } from "@lexical/react/LexicalHorizontalRulePlugin";
import { LinkPlugin } from "@lexical/react/LexicalLinkPlugin";
import { ListPlugin } from "@lexical/react/LexicalListPlugin";
import { MarkdownShortcutPlugin } from "@lexical/react/LexicalMarkdownShortcutPlugin";
import { OnChangePlugin } from "@lexical/react/LexicalOnChangePlugin";
import { RichTextPlugin } from "@lexical/react/LexicalRichTextPlugin";
import { TabIndentationPlugin } from "@lexical/react/LexicalTabIndentationPlugin";
import { TablePlugin } from "@lexical/react/LexicalTablePlugin";
import {
  $createParagraphNode,
  $getRoot,
  $getSelection,
  $isElementNode,
  $isRangeSelection,
  $isTextNode,
  $selectAll,
  type EditorState,
  type LexicalEditor,
  type LexicalNode,
} from "lexical";
import { cn } from "@/lib/utils";
import {
  AUTO_LINK_MATCHERS,
  EMAIL_EDITOR_NODES,
  EMAIL_EDITOR_THEME,
  EMAIL_MARKDOWN_TRANSFORMERS,
  validateUrl,
} from "./lexical/editor-theme";
import { EditorToolbar } from "./lexical/editor-toolbar";
import { FloatingLinkEditorPlugin } from "./lexical/floating-link-editor-plugin";
import { FloatingTextFormatToolbarPlugin } from "./lexical/floating-toolbar-plugin";
import { SlashCommandPlugin } from "./lexical/slash-command-plugin";

export interface LexicalEmailContent {
  html: string;
  text: string;
}

export interface LexicalEmailEditorHandle {
  getContent: () => LexicalEmailContent;
  focus: () => void;
  insertText: (text: string) => void;
  selectAll: () => void;
}

export interface LexicalEmailEditorProps {
  editorKey: string | number;
  editorRef?: RefObject<LexicalEmailEditorHandle | null>;
  initialHtml?: string;
  placeholder?: string;
  disabled?: boolean;
  onChange?: (payload: LexicalEmailContent) => void;
  onEdit?: () => void;
  onDirtyChange?: (hasText: boolean) => void;
  onSubmitShortcut?: () => void;
}

const CHANGE_DEBOUNCE_MS = 150;

function $hasNonWhitespaceText(): boolean {
  const root = $getRoot();

  if (root.getTextContentSize() === 0) {
    return false;
  }

  const stack: LexicalNode[] = [...root.getChildren()];

  while (stack.length > 0) {
    const node = stack.pop();

    if (!node) {
      continue;
    }

    if ($isTextNode(node)) {
      if (node.getTextContent().trim().length > 0) {
        return true;
      }
    } else if ($isElementNode(node)) {
      const children = node.getChildren();

      for (let i = children.length - 1; i >= 0; i -= 1) {
        const child = children[i];

        if (child) {
          stack.push(child);
        }
      }
    }
  }

  return false;
}

function EditableSyncPlugin({ disabled }: { disabled?: boolean }) {
  const [editor] = useLexicalComposerContext();

  useEffect(() => {
    const nextEditable = !disabled;

    if (editor.isEditable() !== nextEditable) {
      editor.setEditable(nextEditable);
    }
  }, [editor, disabled]);

  return null;
}

function HydrateInitialHtmlPlugin({ initialHtml }: { initialHtml?: string }) {
  const [editor] = useLexicalComposerContext();
  const hydratedRef = useRef(false);

  useEffect(() => {
    if (hydratedRef.current) {
      return;
    }

    hydratedRef.current = true;
    const html = initialHtml?.trim();

    if (!html) {
      return;
    }

    editor.update(() => {
      const parser = new DOMParser();
      const dom = parser.parseFromString(html, "text/html");
      const nodes = $generateNodesFromDOM(editor, dom);
      const root = $getRoot();
      root.clear();

      if (nodes.length > 0) {
        root.append(...nodes);
      } else {
        root.append($createParagraphNode());
      }
    });
  }, [editor, initialHtml]);

  return null;
}

function EditorControllerPlugin({
  editorRef,
  onChange,
  onEdit,
  onDirtyChange,
}: {
  editorRef?: RefObject<LexicalEmailEditorHandle | null>;
  onChange?: (payload: LexicalEmailContent) => void;
  onEdit?: () => void;
  onDirtyChange?: (hasText: boolean) => void;
}) {
  const [editor] = useLexicalComposerContext();
  const onChangeRef = useRef(onChange);
  const onEditRef = useRef(onEdit);
  const onDirtyChangeRef = useRef(onDirtyChange);
  const debounceTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const lastHasTextRef = useRef<boolean | null>(null);

  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  useEffect(() => {
    onEditRef.current = onEdit;
  }, [onEdit]);

  useEffect(() => {
    onDirtyChangeRef.current = onDirtyChange;
  }, [onDirtyChange]);

  const readSnapshot = useCallback((): LexicalEmailContent => {
    let html = "<p></p>";
    let text = "";
    editor.getEditorState().read(() => {
      html = $generateHtmlFromNodes(editor);
      text = $getRoot().getTextContent();
    });

    return { html, text };
  }, [editor]);

  useEffect(() => {
    if (!editorRef) {
      return;
    }

    editorRef.current = {
      getContent: readSnapshot,
      focus: () => {
        editor.focus();
      },
      insertText: (text: string) => {
        let hasSelection = false;
        editor.getEditorState().read(() => {
          hasSelection = $isRangeSelection($getSelection());
        });

        if (!hasSelection) {
          editor.getRootElement()?.focus();
        }

        editor.update(() => {
          let selection = $getSelection();

          if (!$isRangeSelection(selection)) {
            $getRoot().selectEnd();
            selection = $getSelection();
          }

          if ($isRangeSelection(selection)) {
            selection.insertText(text);
          }
        });
      },
      selectAll: () => {
        editor.update(
          () => {
            $selectAll();
          },
          { discrete: true },
        );
      },
    };

    return () => {
      editorRef.current = null;
    };
  }, [editor, editorRef, readSnapshot]);

  useEffect(() => {
    return () => {
      if (debounceTimerRef.current !== null) {
        clearTimeout(debounceTimerRef.current);
        debounceTimerRef.current = null;

        if (onChangeRef.current) {
          onChangeRef.current(readSnapshot());
        }
      }
    };
  }, [readSnapshot]);

  const handleLexicalChange = useCallback(
    (editorState: EditorState, activeEditor: LexicalEditor) => {
      const hasText = editorState.read(() => $hasNonWhitespaceText());

      if (lastHasTextRef.current !== hasText) {
        lastHasTextRef.current = hasText;
        onDirtyChangeRef.current?.(hasText);
      }

      onEditRef.current?.();

      if (!onChangeRef.current) {
        return;
      }

      if (debounceTimerRef.current !== null) {
        clearTimeout(debounceTimerRef.current);
      }

      debounceTimerRef.current = setTimeout(() => {
        debounceTimerRef.current = null;
        let html = "<p></p>";
        let text = "";
        activeEditor.getEditorState().read(() => {
          html = $generateHtmlFromNodes(activeEditor);
          text = $getRoot().getTextContent();
        });
        onChangeRef.current?.({ html, text });
      }, CHANGE_DEBOUNCE_MS);
    },
    [],
  );

  return <OnChangePlugin ignoreSelectionChange onChange={handleLexicalChange} />;
}

export const LexicalEmailEditor = memo(function LexicalEmailEditor({
  editorKey,
  editorRef,
  initialHtml,
  placeholder,
  disabled,
  onChange,
  onEdit,
  onDirtyChange,
  onSubmitShortcut,
}: LexicalEmailEditorProps) {
  const [floatingAnchorElem, setFloatingAnchorElem] = useState<HTMLDivElement | null>(null);
  const [isSlashMenuOpen, setIsSlashMenuOpen] = useState(false);
  const [isLinkEditMode, setIsLinkEditMode] = useState(false);
  const onSubmitShortcutRef = useRef(onSubmitShortcut);

  useEffect(() => {
    onSubmitShortcutRef.current = onSubmitShortcut;
  }, [onSubmitShortcut]);

  const initialConfig = useMemo(
    () => ({
      namespace: "TuulikComposeEditor",
      theme: EMAIL_EDITOR_THEME,
      nodes: EMAIL_EDITOR_NODES,
      onError(error: Error) {
        throw error;
      },
    }),
    [],
  );

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Enter" && isImeComposingEvent(event)) {
      return;
    }

    if ((event.metaKey || event.ctrlKey) && event.key === "Enter") {
      event.preventDefault();
      onSubmitShortcutRef.current?.();

      return;
    }

    if (event.key === "Escape" && (isSlashMenuOpen || isLinkEditMode)) {
      event.stopPropagation();
    }
  };

  return (
    <LexicalComposer key={editorKey} initialConfig={initialConfig}>
      <div
        onKeyDown={handleKeyDown}
        className={cn(
          "relative rounded-lg border border-input bg-background focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/30",
          disabled && "pointer-events-none opacity-60",
        )}
      >
        <EditorToolbar disabled={disabled} />
        <div
          ref={setFloatingAnchorElem}
          className="tuulik-lexical-editor relative rounded-b-lg bg-background text-sm"
        >
          <RichTextPlugin
            contentEditable={
              <ContentEditable
                aria-label={placeholder ?? "Email body"}
                className="min-h-52 px-3.5 py-3 outline-none"
              />
            }
            placeholder={
              placeholder ? (
                <div className="pointer-events-none absolute top-3 left-3.5 text-sm text-muted-foreground select-none">
                  {placeholder}
                </div>
              ) : null
            }
            ErrorBoundary={LexicalErrorBoundary}
          />
          <HistoryPlugin />
          <ListPlugin />
          <CheckListPlugin />
          <TabIndentationPlugin />
          <LinkPlugin validateUrl={validateUrl} />
          <AutoLinkPlugin matchers={AUTO_LINK_MATCHERS} />
          <ClickableLinkPlugin />
          <HorizontalRulePlugin />
          <TablePlugin hasCellMerge hasCellBackgroundColor hasTabHandler />
          <MarkdownShortcutPlugin transformers={EMAIL_MARKDOWN_TRANSFORMERS} />
          <EditableSyncPlugin disabled={disabled} />
          <SlashCommandPlugin anchorElem={floatingAnchorElem} onOpenChange={setIsSlashMenuOpen} />
          <FloatingTextFormatToolbarPlugin
            anchorElem={floatingAnchorElem}
            suppressed={isSlashMenuOpen || isLinkEditMode}
          />
          <FloatingLinkEditorPlugin
            anchorElem={floatingAnchorElem}
            onEditModeChange={setIsLinkEditMode}
          />
          <HydrateInitialHtmlPlugin initialHtml={initialHtml} />
          <EditorControllerPlugin
            editorRef={editorRef}
            onChange={onChange}
            onEdit={onEdit}
            onDirtyChange={onDirtyChange}
          />
        </div>
      </div>
    </LexicalComposer>
  );
});
