import { memo, useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { $isCodeNode } from "@lexical/code";
import { $isLinkNode } from "@lexical/link";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { $findMatchingParent, mergeRegister } from "@lexical/utils";
import {
  $getSelection,
  $isRangeSelection,
  COMMAND_PRIORITY_LOW,
  FORMAT_TEXT_COMMAND,
  SELECTION_CHANGE_COMMAND,
} from "lexical";
import {
  BoldIcon,
  Code2Icon,
  ItalicIcon,
  LinkIcon,
  StrikethroughIcon,
  UnderlineIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { OPEN_LINK_EDITOR_COMMAND, type LexicalEditorMode } from "./editor-theme";
import { ToolbarIconButton } from "./toolbar-tooltip";

interface FloatingToolbarState {
  isVisible: boolean;
  isBold: boolean;
  isItalic: boolean;
  isUnderline: boolean;
  isStrikethrough: boolean;
  isCode: boolean;
  isLink: boolean;
}

const INITIAL_FLOATING_STATE: FloatingToolbarState = {
  isVisible: false,
  isBold: false,
  isItalic: false,
  isUnderline: false,
  isStrikethrough: false,
  isCode: false,
  isLink: false,
};

function isSameFloatingState(
  a: FloatingToolbarState,
  b: FloatingToolbarState,
): boolean {
  return (
    a.isVisible === b.isVisible &&
    a.isBold === b.isBold &&
    a.isItalic === b.isItalic &&
    a.isUnderline === b.isUnderline &&
    a.isStrikethrough === b.isStrikethrough &&
    a.isCode === b.isCode &&
    a.isLink === b.isLink
  );
}

export interface FloatingTextFormatToolbarPluginProps {
  anchorElem: HTMLElement | null;
  suppressed?: boolean;
  mode?: LexicalEditorMode;
}

export const FloatingTextFormatToolbarPlugin = memo(
  function FloatingTextFormatToolbarPlugin({
    anchorElem,
    suppressed,
    mode = "email",
  }: FloatingTextFormatToolbarPluginProps) {
    const isPromptMode = mode === "prompt";
    const { t } = useTranslation("composer");
    const [editor] = useLexicalComposerContext();

    const [toolbarState, setToolbarState] = useState<FloatingToolbarState>(
      INITIAL_FLOATING_STATE,
    );
    const [coords, setCoords] = useState<{ top: number; left: number }>({
      top: 0,
      left: 0,
    });
    const positionRafRef = useRef<number | null>(null);

    const cancelPendingPosition = useCallback(() => {
      if (positionRafRef.current !== null) {
        cancelAnimationFrame(positionRafRef.current);
        positionRafRef.current = null;
      }
    }, []);

    useEffect(() => {
      return cancelPendingPosition;
    }, [cancelPendingPosition]);

    const hideToolbar = useCallback(() => {
      cancelPendingPosition();
      setToolbarState((prev) =>
        prev.isVisible ? INITIAL_FLOATING_STATE : prev,
      );
    }, [cancelPendingPosition]);

    const updateToolbar = useCallback(() => {
      if (!anchorElem || suppressed) {
        hideToolbar();
        return;
      }

      const selection = $getSelection();
      if (!$isRangeSelection(selection) || selection.isCollapsed()) {
        hideToolbar();
        return;
      }

      const rawText = selection.getTextContent();
      if (!rawText.trim()) {
        hideToolbar();
        return;
      }

      const anchorNode = selection.anchor.getNode();
      const insideCodeBlock = Boolean(
        $findMatchingParent(anchorNode, (parent) => $isCodeNode(parent)),
      );
      if (insideCodeBlock) {
        hideToolbar();
        return;
      }

      const nextState: FloatingToolbarState = {
        isVisible: true,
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

      cancelPendingPosition();
      positionRafRef.current = requestAnimationFrame(() => {
        positionRafRef.current = null;
        const nativeSelection = window.getSelection();
        if (!nativeSelection || nativeSelection.rangeCount === 0) {
          hideToolbar();
          return;
        }

        const domRange = nativeSelection.getRangeAt(0);
        if (typeof domRange.getBoundingClientRect !== "function") {
          hideToolbar();
          return;
        }
        const rect = domRange.getBoundingClientRect();
        const anchorRect = anchorElem.getBoundingClientRect();
        if (rect.width === 0 && rect.height === 0) {
          hideToolbar();
          return;
        }

        const toolbarWidth = isPromptMode ? 140 : 204;
        const rawTop = rect.top - anchorRect.top - 40;
        const clampedTop =
          rawTop < 6 ? rect.bottom - anchorRect.top + 8 : rawTop;
        const rawLeft =
          rect.left - anchorRect.left + rect.width / 2 - toolbarWidth / 2;
        const maxLeft = Math.max(8, anchorRect.width - toolbarWidth - 8);
        const nextTop = Math.round(Math.max(6, clampedTop));
        const nextLeft = Math.round(Math.min(Math.max(8, rawLeft), maxLeft));

        setCoords((prev) =>
          prev.top === nextTop && prev.left === nextLeft
            ? prev
            : { top: nextTop, left: nextLeft },
        );
        setToolbarState((prev) =>
          isSameFloatingState(prev, nextState) ? prev : nextState,
        );
      });
    }, [anchorElem, cancelPendingPosition, hideToolbar, isPromptMode, suppressed]);

    useEffect(() => {
      return mergeRegister(
        editor.registerUpdateListener(({ editorState }) => {
          editorState.read(() => {
            updateToolbar();
          });
        }),
        editor.registerCommand(
          SELECTION_CHANGE_COMMAND,
          () => {
            updateToolbar();
            return false;
          },
          COMMAND_PRIORITY_LOW,
        ),
      );
    }, [editor, updateToolbar]);

    if (!anchorElem || !toolbarState.isVisible || suppressed) {
      return null;
    }

    const { isBold, isItalic, isUnderline, isStrikethrough, isCode, isLink } =
      toolbarState;

    return createPortal(
      <div
        role="toolbar"
        aria-label={t("modal.toolbar.floatingAria")}
        data-testid="lexical-floating-toolbar"
        style={{ top: `${coords.top}px`, left: `${coords.left}px` }}
        onMouseDown={(event) => event.preventDefault()}
        className="absolute z-40 flex items-center gap-0.5 rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-md"
      >
        <ToolbarIconButton
          active={isBold}
          label={t("modal.toolbar.bold")}
          onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "bold")}
        >
          <BoldIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
        <ToolbarIconButton
          active={isItalic}
          label={t("modal.toolbar.italic")}
          onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "italic")}
        >
          <ItalicIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
        {!isPromptMode && (
          <ToolbarIconButton
            active={isUnderline}
            label={t("modal.toolbar.underline")}
            onClick={() =>
              editor.dispatchCommand(FORMAT_TEXT_COMMAND, "underline")
            }
          >
            <UnderlineIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
        )}
        <ToolbarIconButton
          active={isStrikethrough}
          label={t("modal.toolbar.strikethrough")}
          onClick={() =>
            editor.dispatchCommand(FORMAT_TEXT_COMMAND, "strikethrough")
          }
        >
          <StrikethroughIcon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
        <ToolbarIconButton
          active={isCode}
          label={t("modal.toolbar.inlineCode")}
          onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "code")}
        >
          <Code2Icon className="size-3.5" aria-hidden="true" />
        </ToolbarIconButton>
        {!isPromptMode && (
          <ToolbarIconButton
            active={isLink}
            label={t("modal.toolbar.link")}
            onClick={() =>
              editor.dispatchCommand(OPEN_LINK_EDITOR_COMMAND, undefined)
            }
          >
            <LinkIcon className="size-3.5" aria-hidden="true" />
          </ToolbarIconButton>
        )}
      </div>,
      anchorElem,
    );
  },
);
