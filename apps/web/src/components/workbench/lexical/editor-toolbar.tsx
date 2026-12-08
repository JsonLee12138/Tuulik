import {
  useCallback,
  useEffect,
  useState,
  type ComponentPropsWithoutRef,
  type ReactNode,
} from "react";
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
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { OPEN_LINK_EDITOR_COMMAND, type EmailBlockType } from "./editor-theme";

interface ToolbarIconButtonProps
  extends Omit<ComponentPropsWithoutRef<typeof Button>, "children" | "size"> {
  label: string;
  children: ReactNode;
}

function ToolbarIconButton({
  label,
  children,
  onMouseDown,
  ...buttonProps
}: ToolbarIconButtonProps) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            type="button"
            size="icon-xs"
            aria-label={label}
            onMouseDown={(event) => {
              event.preventDefault();
              onMouseDown?.(event);
            }}
            {...buttonProps}
          >
            {children}
          </Button>
        }
      />
      <TooltipContent side="top">{label}</TooltipContent>
    </Tooltip>
  );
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

export interface EditorToolbarProps {
  disabled?: boolean;
}

export function EditorToolbar({ disabled }: EditorToolbarProps) {
  const { t } = useTranslation("composer");
  const [editor] = useLexicalComposerContext();

  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const [blockType, setBlockType] = useState<EmailBlockType>("paragraph");
  const [elementFormat, setElementFormat] = useState<ElementFormatType>("left");
  const [isBold, setIsBold] = useState(false);
  const [isItalic, setIsItalic] = useState(false);
  const [isUnderline, setIsUnderline] = useState(false);
  const [isStrikethrough, setIsStrikethrough] = useState(false);
  const [isCode, setIsCode] = useState(false);
  const [isLink, setIsLink] = useState(false);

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

    setIsBold(selection.hasFormat("bold"));
    setIsItalic(selection.hasFormat("italic"));
    setIsUnderline(selection.hasFormat("underline"));
    setIsStrikethrough(selection.hasFormat("strikethrough"));
    setIsCode(selection.hasFormat("code"));

    const anchorNode = selection.anchor.getNode();
    const linkParent = $findMatchingParent(anchorNode, (parent) =>
      $isLinkNode(parent),
    );
    setIsLink(Boolean(linkParent));

    let element =
      anchorNode.getKey() === "root"
        ? anchorNode
        : $findMatchingParent(anchorNode, (e) => {
            const parent = e.getParent();
            return parent !== null && $isRootOrShadowRoot(parent);
          });
    if (element === null) {
      element = anchorNode.getTopLevelElementOrThrow();
    }

    const parentElement = $findMatchingParent(anchorNode, $isElementNode);
    const formatHolder = parentElement ?? element;
    if ($isElementNode(formatHolder)) {
      setElementFormat(formatHolder.getFormatType() || "left");
    }

    if ($isListNode(element)) {
      const parentList = $getNearestNodeOfType<ListNode>(anchorNode, ListNode);
      const listType = (parentList ?? element).getListType();
      setBlockType(
        listType === "bullet" || listType === "number" || listType === "check"
          ? listType
          : "paragraph",
      );
      return;
    }

    if ($isHeadingNode(element)) {
      const tag = element.getTag();
      if (tag === "h1" || tag === "h2" || tag === "h3") {
        setBlockType(tag);
        return;
      }
    }

    if ($isCodeNode(element)) {
      setBlockType("code");
      return;
    }

    const type = element.getType();
    if (type === "quote") {
      setBlockType("quote");
    } else {
      setBlockType("paragraph");
    }
  }, []);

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
          setCanUndo(payload);
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
      editor.registerCommand(
        CAN_REDO_COMMAND,
        (payload) => {
          setCanRedo(payload);
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
    );
  }, [editor, syncToolbarState]);

  const ensureEditorSelectionAndDispatch = (
    fn: () => void,
  ) => {
    let hasSelection = false;
    editor.getEditorState().read(() => {
      hasSelection = $isRangeSelection($getSelection());
    });
    if (hasSelection) {
      fn();
      return;
    }
    editor.focus(() => {
      fn();
    });
  };

  const dispatchWithSelection = <T,>(
    command: LexicalCommand<T>,
    payload: T,
  ) => {
    ensureEditorSelectionAndDispatch(() => {
      editor.dispatchCommand(command, payload);
    });
  };

  const applyBlockType = (target: EmailBlockType) => {
    if (target === "bullet") {
      ensureEditorSelectionAndDispatch(() => {
        editor.dispatchCommand(
          blockType === "bullet"
            ? REMOVE_LIST_COMMAND
            : INSERT_UNORDERED_LIST_COMMAND,
          undefined,
        );
      });
      return;
    }
    if (target === "number") {
      ensureEditorSelectionAndDispatch(() => {
        editor.dispatchCommand(
          blockType === "number"
            ? REMOVE_LIST_COMMAND
            : INSERT_ORDERED_LIST_COMMAND,
          undefined,
        );
      });
      return;
    }
    if (target === "check") {
      ensureEditorSelectionAndDispatch(() => {
        editor.dispatchCommand(
          blockType === "check"
            ? REMOVE_LIST_COMMAND
            : INSERT_CHECK_LIST_COMMAND,
          undefined,
        );
      });
      return;
    }

    editor.update(() => {
      const selection = getOrSelectEnd();
      if (!selection) {
        return;
      }
      if (target === "paragraph") {
        $setBlocksType(selection, () => $createParagraphNode());
      } else if (target === "h1" || target === "h2" || target === "h3") {
        $setBlocksType(selection, () => $createHeadingNode(target));
      } else if (target === "quote") {
        $setBlocksType(selection, () => $createQuoteNode());
      } else if (target === "code") {
        $setBlocksType(selection, () => $createCodeNode());
      }
    });
  };

  const clearFormatting = () => {
    editor.update(() => {
      const selection = getOrSelectEnd();
      if (!selection) {
        return;
      }
      for (const fmt of [
        "bold",
        "italic",
        "underline",
        "strikethrough",
        "code",
      ] as const) {
        if (selection.hasFormat(fmt)) {
          selection.formatText(fmt);
        }
      }
      $setBlocksType(selection, () => $createParagraphNode());
    });
  };

  return (
    <div
      role="toolbar"
      aria-label="Rich text formatting"
      className="flex flex-wrap items-center gap-0.5 rounded-t-lg border-b border-border/70 bg-muted/30 px-2 py-1.5"
    >
      <ToolbarIconButton
        variant="ghost"
        disabled={disabled || !canUndo}
        label={t("modal.toolbar.undo")}
        onClick={() => editor.dispatchCommand(UNDO_COMMAND, undefined)}
      >
        <Undo2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant="ghost"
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
            applyBlockType(value as EmailBlockType);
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
          {BLOCK_TYPE_OPTIONS.map((kind) => (
            <SelectItem key={kind} value={kind}>
              {getBlockTypeLabel(kind)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        variant={isBold ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isBold}
        label={t("modal.toolbar.bold")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "bold")}
      >
        <BoldIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={isItalic ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isItalic}
        label={t("modal.toolbar.italic")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "italic")}
      >
        <ItalicIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={isUnderline ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isUnderline}
        label={t("modal.toolbar.underline")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "underline")}
      >
        <UnderlineIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={isStrikethrough ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isStrikethrough}
        label={t("modal.toolbar.strikethrough")}
        onClick={() =>
          dispatchWithSelection(FORMAT_TEXT_COMMAND, "strikethrough")
        }
      >
        <StrikethroughIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={isCode ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isCode}
        label={t("modal.toolbar.inlineCode")}
        onClick={() => dispatchWithSelection(FORMAT_TEXT_COMMAND, "code")}
      >
        <Code2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={isLink ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={isLink}
        label={t("modal.toolbar.link")}
        onClick={() => dispatchWithSelection(OPEN_LINK_EDITOR_COMMAND, undefined)}
      >
        <LinkIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        variant={blockType === "bullet" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={blockType === "bullet"}
        label={t("modal.toolbar.bulletList")}
        onClick={() => applyBlockType("bullet")}
      >
        <ListIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={blockType === "number" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={blockType === "number"}
        label={t("modal.toolbar.numberedList")}
        onClick={() => applyBlockType("number")}
      >
        <ListOrderedIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={blockType === "check" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={blockType === "check"}
        label={t("modal.toolbar.checkList")}
        onClick={() => applyBlockType("check")}
      >
        <CheckSquareIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={blockType === "quote" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={blockType === "quote"}
        label={t("modal.toolbar.quote")}
        onClick={() => applyBlockType("quote")}
      >
        <QuoteIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={blockType === "code" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={blockType === "code"}
        label={t("modal.toolbar.codeBlock")}
        onClick={() => applyBlockType("code")}
      >
        <FileCode2Icon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant="ghost"
        disabled={disabled}
        label={t("modal.toolbar.divider")}
        onClick={() =>
          dispatchWithSelection(INSERT_HORIZONTAL_RULE_COMMAND, undefined)
        }
      >
        <MinusIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant="ghost"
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
        variant={elementFormat === "left" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={elementFormat === "left"}
        label={t("modal.toolbar.alignLeft")}
        onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "left")}
      >
        <AlignLeftIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={elementFormat === "center" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={elementFormat === "center"}
        label={t("modal.toolbar.alignCenter")}
        onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "center")}
      >
        <AlignCenterIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
      <ToolbarIconButton
        variant={elementFormat === "right" ? "secondary" : "ghost"}
        disabled={disabled}
        aria-pressed={elementFormat === "right"}
        label={t("modal.toolbar.alignRight")}
        onClick={() => dispatchWithSelection(FORMAT_ELEMENT_COMMAND, "right")}
      >
        <AlignRightIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>

      <Separator orientation="vertical" className="mx-1 h-4" />

      <ToolbarIconButton
        variant="ghost"
        disabled={disabled}
        label={t("modal.toolbar.clearFormatting")}
        onClick={clearFormatting}
      >
        <EraserIcon className="size-3.5" aria-hidden="true" />
      </ToolbarIconButton>
    </div>
  );
}
