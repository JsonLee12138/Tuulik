import { memo, useCallback, useEffect, useRef, useState } from "react";
import { $createCodeNode, $isCodeNode } from "@lexical/code";
import { $isLinkNode } from "@lexical/link";
import {
  $isListNode,
  INSERT_CHECK_LIST_COMMAND,
  INSERT_ORDERED_LIST_COMMAND,
  INSERT_UNORDERED_LIST_COMMAND,
  ListNode,
  REMOVE_LIST_COMMAND,
} from "@lexical/list";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { INSERT_HORIZONTAL_RULE_COMMAND } from "@lexical/react/LexicalHorizontalRuleNode";
import {
  $createHeadingNode,
  $createQuoteNode,
  $isHeadingNode,
} from "@lexical/rich-text";
import { $setBlocksType } from "@lexical/selection";
import { INSERT_TABLE_COMMAND } from "@lexical/table";
import {
  $findMatchingParent,
  $getNearestNodeOfType,
  mergeRegister,
} from "@lexical/utils";
import {
  $createParagraphNode,
  $getRoot,
  $getSelection,
  $isElementNode,
  $isRangeSelection,
  $isRootOrShadowRoot,
  $isTextNode,
  CAN_REDO_COMMAND,
  CAN_UNDO_COMMAND,
  COMMAND_PRIORITY_LOW,
  FORMAT_ELEMENT_COMMAND,
  FORMAT_TEXT_COMMAND,
  REDO_COMMAND,
  SELECTION_CHANGE_COMMAND,
  UNDO_COMMAND,
  type ElementFormatType,
  type LexicalCommand,
  type LexicalNode,
  type RangeSelection,
} from "lexical";
import {
  AlignCenterIcon,
  AlignLeftIcon,
  AlignRightIcon,
  BoldIcon,
  CheckSquareIcon,
  Code2Icon,
  EraserIcon,
  FileCode2Icon,
  ItalicIcon,
  LinkIcon,
  ListIcon,
  ListOrderedIcon,
  MinusIcon,
  QuoteIcon,
  Redo2Icon,
  StrikethroughIcon,
  TableIcon,
  UnderlineIcon,
  Undo2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import {
  OPEN_LINK_EDITOR_COMMAND,
  type EmailBlockType,
  type LexicalEditorMode,
} from "./editor-theme";
import { ToolbarIconButton } from "./toolbar-tooltip";

interface ToolbarState {
  blockType: EmailBlockType;
  elementFormat: ElementFormatType;
  isBold: boolean;
  isItalic: boolean;
  isUnderline: boolean;
  isStrikethrough: boolean;
  isCode: boolean;
  isLink: boolean;
}

const INITIAL_TOOLBAR_STATE: ToolbarState = {
  blockType: "paragraph",
  elementFormat: "left",
  isBold: false,
  isItalic: false,
  isUnderline: false,
  isStrikethrough: false,
  isCode: false,
  isLink: false,
};

function isSameToolbarState(a: ToolbarState, b: ToolbarState): boolean {
  return (
    a.blockType === b.blockType &&
    a.elementFormat === b.elementFormat &&
    a.isBold === b.isBold &&
    a.isItalic === b.isItalic &&
    a.isUnderline === b.isUnderline &&
    a.isStrikethrough === b.isStrikethrough &&
    a.isCode === b.isCode &&
    a.isLink === b.isLink
  );
}

function getTopLevelBlock(anchorNode: LexicalNode): LexicalNode {
  const found =
    anchorNode.getKey() === "root"
      ? anchorNode
      : $findMatchingParent(anchorNode, (node) => {
          const parent = node.getParent();
          return parent !== null && $isRootOrShadowRoot(parent);
        });
  return found ?? anchorNode.getTopLevelElementOrThrow();
}

function resolveBlockType(anchorNode: LexicalNode): EmailBlockType {
  const element = getTopLevelBlock(anchorNode);

  if ($isListNode(element)) {
    const parentList = $getNearestNodeOfType<ListNode>(anchorNode, ListNode);
    const listType = (parentList ?? element).getListType();
    return listType === "bullet" ||
      listType === "number" ||
      listType === "check"
      ? listType
      : "paragraph";
  }

  if ($isHeadingNode(element)) {
    const tag = element.getTag();
    if (tag === "h1" || tag === "h2" || tag === "h3") {
      return tag;
    }
  }

  if ($isCodeNode(element)) {
    return "code";
  }

  return element.getType() === "quote" ? "quote" : "paragraph";
}

function getOrSelectEnd(): RangeSelection | null {
  let selection = $getSelection();
  if (!$isRangeSelection(selection)) {
    $getRoot().selectEnd();
    selection = $getSelection();
  }
  return $isRangeSelection(selection) ? selection : null;
}

const BLOCK_TYPE_OPTIONS: ReadonlyArray<EmailBlockType> = [
  "paragraph",
  "h1",
  "h2",
  "h3",
  "bullet",
  "number",
  "check",
  "quote",
  "code",
];

const PROMPT_BLOCK_TYPE_OPTIONS: ReadonlyArray<EmailBlockType> = [
  "paragraph",
  "h1",
  "h2",
  "h3",
  "bullet",
  "number",
  "quote",
  "code",
];

export interface EditorToolbarProps {
  disabled?: boolean;
  mode?: LexicalEditorMode;
}

export const EditorToolbar = memo(function EditorToolbar({
  disabled,
  mode = "email",
}: EditorToolbarProps) {
  const isPromptMode = mode === "prompt";
  const blockTypeOptions = isPromptMode
    ? PROMPT_BLOCK_TYPE_OPTIONS
    : BLOCK_TYPE_OPTIONS;
  const { t } = useTranslation("composer");
  const [editor] = useLexicalComposerContext();

  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [toolbarState, setToolbarState] = useState<ToolbarState>(
    INITIAL_TOOLBAR_STATE,
  );
  const focusRafRef = useRef<number | null>(null);
  const focusTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (focusRafRef.current !== null) {
        cancelAnimationFrame(focusRafRef.current);
      }
      if (focusTimerRef.current !== null) {
        clearTimeout(focusTimerRef.current);
      }
    };
  }, []);

  const scheduleEditorFocus = useCallback(() => {
    const focusRoot = () => {
      const rootElem = editor.getRootElement();
      if (rootElem && document.activeElement !== rootElem) {
        rootElem.focus({ preventScroll: true });
      }
    };
    if (focusRafRef.current !== null) {
      cancelAnimationFrame(focusRafRef.current);
    }
    if (focusTimerRef.current !== null) {
      clearTimeout(focusTimerRef.current);
    }
    focusRafRef.current = requestAnimationFrame(() => {
      focusRafRef.current = null;
      focusRoot();
    });
    focusTimerRef.current = setTimeout(() => {
      focusTimerRef.current = null;
      focusRoot();
    }, 0);
  }, [editor]);

  const getBlockTypeLabel = (kind: EmailBlockType): string => {
    switch (kind) {
      case "paragraph":
        return t("modal.toolbar.paragraph");
      case "h1":
        return t("modal.toolbar.h1");
      case "h2":
        return t("modal.toolbar.h2");
      case "h3":
        return t("modal.toolbar.h3");
      case "bullet":
        return t("modal.toolbar.bulletList");
      case "number":
        return t("modal.toolbar.numberedList");
      case "check":
        return t("modal.toolbar.checkList");
      case "quote":
        return t("modal.toolbar.quote");
      case "code":
        return t("modal.toolbar.codeBlock");
    }
  };

  const syncToolbarState = useCallback(() => {
    const selection = $getSelection();
    if (!$isRangeSelection(selection)) {
      return;
    }

    const anchorNode = selection.anchor.getNode();
    const element = getTopLevelBlock(anchorNode);
    const blockParent = $findMatchingParent(
      anchorNode,
      (node) => $isElementNode(node) && !node.isInline(),
    );
    const formatHolder = blockParent ?? element;
    const elementFormat: ElementFormatType = $isElementNode(formatHolder)
      ? formatHolder.getFormatType() || "left"
      : "left";

    const nextState: ToolbarState = {
      blockType: resolveBlockType(anchorNode),
      elementFormat,
      isBold: selection.hasFormat("bold"),
      isItalic: selection.hasFormat("italic"),
      isUnderline: isPromptMode ? false : selection.hasFormat("underline"),
      isStrikethrough: selection.hasFormat("strikethrough"),
      isCode: selection.hasFormat("code"),
      isLink: isPromptMode
        ? false
        : Boolean(
            $findMatchingParent(anchorNode, (parent) => $isLinkNode(parent)),
          ),
    };

    setToolbarState((prev) =>
      isSameToolbarState(prev, nextState) ? prev : nextState,
    );
  }, [isPromptMode]);

  useEffect(() => {
    return mergeRegister(
      editor.registerUpdateListener(({ editorState }) => {
        editorState.read(() => {
          syncToolbarState();
        });
      }),
      editor.registerCommand(
        SELECTION_CHANGE_COMMAND,
        () => {
          syncToolbarState();
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
      editor.registerCommand(
        CAN_UNDO_COMMAND,
        (payload) => {
          setCanUndo((prev) => (prev === payload ? prev : payload));
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
      editor.registerCommand(
        CAN_REDO_COMMAND,
        (payload) => {
          setCanRedo((prev) => (prev === payload ? prev : payload));
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
    );
  }, [editor, syncToolbarState]);

  const ensureEditorSelectionAndRun = useCallback(
    (fn: () => void) => {
      const rootElem = editor.getRootElement();
      const hasSelection = editor.getEditorState().read(() => {
        return $isRangeSelection($getSelection());
      });
      if (!hasSelection) {
        editor.focus(() => {
          fn();
        });
        return;
      }
      if (rootElem && document.activeElement !== rootElem) {
        const nativeSel = window.getSelection();
        const selectionInsideRoot =
          nativeSel !== null &&
          nativeSel.rangeCount > 0 &&
          rootElem.contains(nativeSel.anchorNode);
        if (!selectionInsideRoot) {
          rootElem.focus({ preventScroll: true });
          editor.focus(() => {
            fn();
          });
          return;
        }
        if (document.activeElement !== document.body) {
          rootElem.focus({ preventScroll: true });
        }
      }
      fn();
    },
    [editor],
  );

  const dispatchWithSelection = useCallback(
    <T,>(command: LexicalCommand<T>, payload: T) => {
      ensureEditorSelectionAndRun(() => {
        editor.dispatchCommand(command, payload);
      });
    },
    [editor, ensureEditorSelectionAndRun],
  );

  const applyBlockType = useCallback(
    (
      target: EmailBlockType,
      options?: { toggleIfActive?: boolean; refocusEditor?: boolean },
    ) => {
      const toggleIfActive = options?.toggleIfActive ?? true;
      const refocusEditor = options?.refocusEditor ?? false;

      ensureEditorSelectionAndRun(() => {
        const liveBlockType: EmailBlockType = editor
          .getEditorState()
          .read(() => {
            const selection = $getSelection();
            return $isRangeSelection(selection)
              ? resolveBlockType(selection.anchor.getNode())
              : "paragraph";
          });

        const shouldToggleListOff =
          toggleIfActive &&
          liveBlockType === target &&
          (target === "bullet" || target === "number" || target === "check");

        if (shouldToggleListOff) {
          editor.dispatchCommand(REMOVE_LIST_COMMAND, undefined);
          return;
        }

        const resolvedTarget =
          toggleIfActive &&
          liveBlockType === target &&
          (target === "quote" || target === "code")
            ? "paragraph"
            : target;

        if (resolvedTarget === "bullet") {
          editor.dispatchCommand(INSERT_UNORDERED_LIST_COMMAND, undefined);
        } else if (resolvedTarget === "number") {
          editor.dispatchCommand(INSERT_ORDERED_LIST_COMMAND, undefined);
        } else if (resolvedTarget === "check") {
          editor.dispatchCommand(INSERT_CHECK_LIST_COMMAND, undefined);
        } else {
          editor.update(
            () => {
              const selection = getOrSelectEnd();
              if (!selection) {
                return;
              }
              if (resolvedTarget === "paragraph") {
                $setBlocksType(selection, () => $createParagraphNode());
              } else if (
                resolvedTarget === "h1" ||
                resolvedTarget === "h2" ||
                resolvedTarget === "h3"
              ) {
                $setBlocksType(selection, () =>
                  $createHeadingNode(resolvedTarget),
                );
              } else if (resolvedTarget === "quote") {
                $setBlocksType(selection, () => $createQuoteNode());
              } else if (resolvedTarget === "code") {
                $setBlocksType(selection, () => $createCodeNode());
              }
            },
            { discrete: true },
          );
        }
      });

      if (refocusEditor) {
        scheduleEditorFocus();
      }
    },
    [editor, ensureEditorSelectionAndRun, scheduleEditorFocus],
  );

  const clearFormatting = useCallback(() => {
    ensureEditorSelectionAndRun(() => {
      const inList = editor.getEditorState().read(() => {
        const selection = $getSelection();
        if (!$isRangeSelection(selection)) {
          return false;
        }
        const currentType = resolveBlockType(selection.anchor.getNode());
        return (
          currentType === "bullet" ||
          currentType === "number" ||
          currentType === "check"
        );
      });
      if (inList) {
        editor.dispatchCommand(REMOVE_LIST_COMMAND, undefined);
      }
      editor.update(
        () => {
          const selection = getOrSelectEnd();
          if (!selection) {
            return;
          }
          selection.setFormat(0);
          for (const node of selection.getNodes()) {
            if ($isTextNode(node) && node.getFormat() !== 0) {
              node.setFormat(0);
            }
          }
          $setBlocksType(selection, () => $createParagraphNode());
        },
        { discrete: true },
      );
      if (!isPromptMode) {
        editor.dispatchCommand(FORMAT_ELEMENT_COMMAND, "");
      }
    });
  }, [editor, ensureEditorSelectionAndRun, isPromptMode]);

  const {
    blockType,
    elementFormat,
    isBold,
    isItalic,
    isUnderline,
    isStrikethrough,
    isCode,
    isLink,
  } = toolbarState;

  return (
    <div
      role="toolbar"
      aria-label="Rich text formatting"
      className="flex flex-wrap items-center gap-0.5 rounded-t-lg border-b border-border/70 bg-muted/30 px-2 py-1.5"
    >
      <ToolbarIconButton
        disabled={disabled || !canUndo}
        label={t("modal.toolbar.undo")}
        onClick={() => editor.dispatchCommand(UNDO_COMMAND, undefined)}
      >
        <Undo2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        disabled={disabled || !canRedo}
        label={t("modal.toolbar.redo")}
        onClick={() => editor.dispatchCommand(REDO_COMMAND, undefined)}
      >
        <Redo2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>

      <Separator orientation="vertical" className="mx-1 h-4" />

      <Select
        value={blockType}
        disabled={disabled}
        onValueChange={(value) => {
          if (value) {
            applyBlockType(value as EmailBlockType, {
              toggleIfActive: false,
              refocusEditor: true,
            });
          }
        }}
      >
        <SelectTrigger
          size="sm"
          aria-label={t("modal.toolbar.blockTypeAria")}
          className="h-7 min-w-24 border-border/60 bg-background/70 px-2 text-xs"
        >
          <SelectValue>{getBlockTypeLabel(blockType)}</SelectValue>
        </SelectTrigger>
        <SelectContent>
          {blockTypeOptions.map((kind) => (
            <SelectItem key={kind} value={kind}>
              {getBlockTypeLabel(kind)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        active={isBold}
        disabled={disabled}
        label={t("modal.toolbar.bold")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "bold")}
      >
        <BoldIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        active={isItalic}
        disabled={disabled}
        label={t("modal.toolbar.italic")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "italic")}
      >
        <ItalicIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      {!isPromptMode && (
        <ToolbarIconButton
          active={isUnderline}
          disabled={disabled}
          label={t("modal.toolbar.underline")}
          onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "underline")}
        >
          <UnderlineIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
      )}
      <ToolbarIconButton
        active={isStrikethrough}
        disabled={disabled}
        label={t("modal.toolbar.strikethrough")}
        onClick={() =>
          dispatchWithSelection(FORMAT_TEXT_COMMAND, "strikethrough")
        }
      >
        <StrikethroughIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        active={isCode}
        disabled={disabled}
        label={t("modal.toolbar.inlineCode")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "code")}
      >
        <Code2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      {!isPromptMode && (
        <ToolbarIconButton
          active={isLink}
          disabled={disabled}
          label={t("modal.toolbar.link")}
          onClick={() => dispatchWithSelection(OPEN_LINK_EDITOR_COMMAND, undefined)}
        >
          <LinkIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
      )}

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        active={blockType === "bullet"}
        disabled={disabled}
        label={t("modal.toolbar.bulletList")}
        onClick={() => applyBlockType("bullet")}
      >
        <ListIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        active={blockType === "number"}
        disabled={disabled}
        label={t("modal.toolbar.numberedList")}
        onClick={() => applyBlockType("number")}
      >
        <ListOrderedIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      {!isPromptMode && (
        <ToolbarIconButton
          active={blockType === "check"}
          disabled={disabled}
          label={t("modal.toolbar.checkList")}
          onClick={() => applyBlockType("check")}
        >
          <CheckSquareIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
      )}
      <ToolbarIconButton
        active={blockType === "quote"}
        disabled={disabled}
        label={t("modal.toolbar.quote")}
        onClick={() => applyBlockType("quote")}
      >
        <QuoteIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        active={blockType === "code"}
        disabled={disabled}
        label={t("modal.toolbar.codeBlock")}
        onClick={() => applyBlockType("code")}
      >
        <FileCode2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      {!isPromptMode && (
        <>
          <ToolbarIconButton
            disabled={disabled}
            label={t("modal.toolbar.divider")}
            onClick={() =>
              dispatchWithSelection(INSERT_HORIZONTAL_RULE_COMMAND, undefined)
            }
          >
            <MinusIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
          <ToolbarIconButton
            disabled={disabled}
            label={t("modal.toolbar.table")}
            onClick={() =>
              dispatchWithSelection(INSERT_TABLE_COMMAND, {
                columns: "3",
                rows: "3",
              })
            }
          >
            <TableIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>

          <Separator orientation="vertical" className="mx-1 h-4" />

          <ToolbarIconButton
            active={elementFormat === "left"}
            disabled={disabled}
            label={t("modal.toolbar.alignLeft")}
            onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "left")}
          >
            <AlignLeftIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
          <ToolbarIconButton
            active={elementFormat === "center"}
            disabled={disabled}
            label={t("modal.toolbar.alignCenter")}
            onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "center")}
          >
            <AlignCenterIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
          <ToolbarIconButton
            active={elementFormat === "right"}
            disabled={disabled}
            label={t("modal.toolbar.alignRight")}
            onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "right")}
          >
            <AlignRightIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
        </>
      )}

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        disabled={disabled}
        label={t("modal.toolbar.clearFormatting")}
        onClick={clearFormatting}
      >
        <EraserIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
    </div>
  );
});
