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
import { $convertFromMarkdownString, $convertToMarkdownString } from "@lexical/markdown";
import { LexicalComposer } from "@lexical/react/LexicalComposer";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { ContentEditable } from "@lexical/react/LexicalContentEditable";
import { LexicalErrorBoundary } from "@lexical/react/LexicalErrorBoundary";
import { HistoryPlugin } from "@lexical/react/LexicalHistoryPlugin";
import { ListPlugin } from "@lexical/react/LexicalListPlugin";
import { MarkdownShortcutPlugin } from "@lexical/react/LexicalMarkdownShortcutPlugin";
import { OnChangePlugin } from "@lexical/react/LexicalOnChangePlugin";
import { RichTextPlugin } from "@lexical/react/LexicalRichTextPlugin";
import { TabIndentationPlugin } from "@lexical/react/LexicalTabIndentationPlugin";
import { $getRoot, type EditorState, type LexicalEditor } from "lexical";
import { isImeComposingEvent } from "@/lib/ime";
import { cn } from "@/lib/utils";
import {
  EMAIL_EDITOR_THEME,
  PROMPT_EDITOR_NODES,
  PROMPT_MARKDOWN_TRANSFORMERS,
  TUULIK_HYDRATE_TAG,
} from "@/components/workbench/lexical/editor-theme";
import { EditorToolbar } from "@/components/workbench/lexical/editor-toolbar";
import { FloatingTextFormatToolbarPlugin } from "@/components/workbench/lexical/floating-toolbar-plugin";
import { SlashCommandPlugin } from "@/components/workbench/lexical/slash-command-plugin";

export interface LexicalPromptEditorHandle {
  getMarkdown: () => string;
  focus: () => void;
}

export interface LexicalPromptEditorProps {
  editorKey: string | number;
  editorRef?: RefObject<LexicalPromptEditorHandle | null>;
  initialMarkdown?: string;
  placeholder?: string;
  ariaLabel?: string;
  autoFocus?: boolean;
  disabled?: boolean;
  onChange?: (markdown: string) => void;
  onEdit?: () => void;
  onSubmitShortcut?: () => void;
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

function HydrateInitialMarkdownPlugin({
  initialMarkdown,
  autoFocus,
}: {
  initialMarkdown?: string;
  autoFocus?: boolean;
}) {
  const [editor] = useLexicalComposerContext();
  const hydratedRef = useRef(false);

  useEffect(() => {
    if (hydratedRef.current) {
      return;
    }

    hydratedRef.current = true;
    const raw = initialMarkdown ?? "";

    if (!raw.trim()) {
      if (autoFocus) {
        editor.focus();
      }

      return;
    }

    editor.update(
      () => {
        $convertFromMarkdownString(raw, PROMPT_MARKDOWN_TRANSFORMERS);
      },
      { tag: TUULIK_HYDRATE_TAG },
    );

    if (autoFocus) {
      editor.focus();
    }
  }, [autoFocus, editor, initialMarkdown]);

  return null;
}

function PromptControllerPlugin({
  editorRef,
  onChange,
  onEdit,
}: {
  editorRef?: RefObject<LexicalPromptEditorHandle | null>;
  onChange?: (markdown: string) => void;
  onEdit?: () => void;
}) {
  const [editor] = useLexicalComposerContext();
  const onChangeRef = useRef(onChange);
  const onEditRef = useRef(onEdit);

  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  useEffect(() => {
    onEditRef.current = onEdit;
  }, [onEdit]);

  const readMarkdown = useCallback((): string => {
    let md = "";
    editor.getEditorState().read(() => {
      // `*_UNDERSCORE` transformers are excluded in `PROMPT_MARKDOWN_TRANSFORMERS`,
      // so escaping `_` would only corrupt literal email/domain identifiers.
      md = $convertToMarkdownString(PROMPT_MARKDOWN_TRANSFORMERS).replace(/\\_/g, "_");

      if (!md.trim()) {
        const plain = $getRoot().getTextContent();

        if (!plain.trim()) {
          md = "";
        }
      }
    });

    return md;
  }, [editor]);

  useEffect(() => {
    if (!editorRef) {
      return;
    }

    editorRef.current = {
      getMarkdown: readMarkdown,
      focus: () => {
        editor.focus();
      },
    };

    return () => {
      editorRef.current = null;
    };
  }, [editor, editorRef, readMarkdown]);

  const handleLexicalChange = useCallback(
    (editorState: EditorState, _editor: LexicalEditor, tags: Set<string>) => {
      if (tags.has(TUULIK_HYDRATE_TAG)) {
        return;
      }

      onEditRef.current?.();

      if (!onChangeRef.current) {
        return;
      }

      let md = "";
      editorState.read(() => {
        md = $convertToMarkdownString(PROMPT_MARKDOWN_TRANSFORMERS).replace(/\\_/g, "_");
      });
      onChangeRef.current(md);
    },
    [],
  );

  return <OnChangePlugin ignoreSelectionChange onChange={handleLexicalChange} />;
}

export const LexicalPromptEditor = memo(function LexicalPromptEditor({
  editorKey,
  editorRef,
  initialMarkdown,
  placeholder,
  ariaLabel,
  autoFocus,
  disabled,
  onChange,
  onEdit,
  onSubmitShortcut,
}: LexicalPromptEditorProps) {
  const [floatingAnchorElem, setFloatingAnchorElem] = useState<HTMLDivElement | null>(null);
  const [isSlashMenuOpen, setIsSlashMenuOpen] = useState(false);
  const onSubmitShortcutRef = useRef(onSubmitShortcut);

  useEffect(() => {
    onSubmitShortcutRef.current = onSubmitShortcut;
  }, [onSubmitShortcut]);

  const initialConfig = useMemo(
    () => ({
      namespace: "TuulikPromptEditor",
      theme: EMAIL_EDITOR_THEME,
      nodes: PROMPT_EDITOR_NODES,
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

    if (event.key === "Escape" && isSlashMenuOpen) {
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
        <EditorToolbar mode="prompt" disabled={disabled} />
        <div
          ref={setFloatingAnchorElem}
          className="tuulik-lexical-editor relative rounded-b-lg bg-background text-sm"
        >
          <RichTextPlugin
            contentEditable={
              <ContentEditable
                aria-label={ariaLabel ?? placeholder ?? "Preference profile editor"}
                className="min-h-40 px-3.5 py-3 outline-none"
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
          <TabIndentationPlugin />
          <MarkdownShortcutPlugin transformers={PROMPT_MARKDOWN_TRANSFORMERS} />
          <EditableSyncPlugin disabled={disabled} />
          <SlashCommandPlugin
            mode="prompt"
            anchorElem={floatingAnchorElem}
            onOpenChange={setIsSlashMenuOpen}
          />
          <FloatingTextFormatToolbarPlugin
            mode="prompt"
            anchorElem={floatingAnchorElem}
            suppressed={isSlashMenuOpen}
          />
          <HydrateInitialMarkdownPlugin initialMarkdown={initialMarkdown} autoFocus={autoFocus} />
          <PromptControllerPlugin editorRef={editorRef} onChange={onChange} onEdit={onEdit} />
        </div>
      </div>
    </LexicalComposer>
  );
});
