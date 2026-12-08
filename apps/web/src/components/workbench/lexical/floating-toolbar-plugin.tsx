import { useCallback, useEffect, useState } from "react";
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
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { OPEN_LINK_EDITOR_COMMAND } from "./editor-theme";

export interface FloatingTextFormatToolbarPluginProps {
  anchorElem: HTMLElement | null;
  suppressed?: boolean;
}

export function FloatingTextFormatToolbarPlugin({
  anchorElem,
  suppressed,
}: FloatingTextFormatToolbarPluginProps) {
  const { t } = useTranslation("composer");
  const [editor] = useLexicalComposerContext();

  const [isVisible, setIsVisible] = useState(false);
  const [isBold, setIsBold] = useState(false);
  const [isItalic, setIsItalic] = useState(false);
  const [isUnderline, setIsUnderline] = useState(false);
  const [isStrikethrough, setIsStrikethrough] = useState(false);
  const [isCode, setIsCode] = useState(false);
  const [isLink, setIsLink] = useState(false);
  const [coords, setCoords] = useState<{ top: number; left: number }>({
    top: 0,
    left: 0,
  });

  const updateToolbar = useCallback(() => {
    if (!anchorElem || suppressed) {
      setIsVisible(false);
      return;
    }

    const selection = $getSelection();
    if (!$isRangeSelection(selection) || selection.isCollapsed()) {
      setIsVisible(false);
      return;
    }

    const rawText = selection.getTextContent();
    if (!rawText.trim()) {
      setIsVisible(false);
      return;
    }

    const anchorNode = selection.anchor.getNode();
    const insideCodeBlock = Boolean(
      $findMatchingParent(anchorNode, (parent) => $isCodeNode(parent)),
    );
    if (insideCodeBlock) {
      setIsVisible(false);
      return;
    }

    const nativeSelection = window.getSelection();
    if (!nativeSelection || nativeSelection.rangeCount === 0) {
      setIsVisible(false);
      return;
    }

    const domRange = nativeSelection.getRangeAt(0);
    if (typeof domRange.getBoundingClientRect !== "function") {
      setIsVisible(false);
      return;
    }
    const rect = domRange.getBoundingClientRect();
    const anchorRect = anchorElem.getBoundingClientRect();
    if (rect.width === 0 && rect.height === 0) {
      setIsVisible(false);
      return;
    }

    const hasLink = Boolean(
      $findMatchingParent(anchorNode, (parent) => $isLinkNode(parent)),
    );
    setIsBold(selection.hasFormat("bold"));
    setIsItalic(selection.hasFormat("italic"));
    setIsUnderline(selection.hasFormat("underline"));
    setIsStrikethrough(selection.hasFormat("strikethrough"));
    setIsCode(selection.hasFormat("code"));
    setIsLink(hasLink);

    const toolbarWidth = 204;
    const rawTop = rect.top - anchorRect.top - 40;
    const clampedTop = rawTop < 6 ? rect.bottom - anchorRect.top + 8 : rawTop;
    const rawLeft =
      rect.left - anchorRect.left + rect.width / 2 - toolbarWidth / 2;
    const maxLeft = Math.max(8, anchorRect.width - toolbarWidth - 8);
    setCoords({
      top: Math.max(6, clampedTop),
      left: Math.min(Math.max(8, rawLeft), maxLeft),
    });
    setIsVisible(true);
  }, [anchorElem, suppressed]);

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

  if (!anchorElem || !isVisible || suppressed) {
    return null;
  }

  return createPortal(
    <div
      role="toolbar"
      aria-label={t("modal.toolbar.floatingAria")}
      data-testid="lexical-floating-toolbar"
      style={{ top: `${coords.top}px`, left: `${coords.left}px` }}
      onMouseDown={(event) => event.preventDefault()}
      className="absolute z-40 flex items-center gap-0.5 rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-md"
    >
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isBold ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isBold}
              aria-label={t("modal.toolbar.bold")}
              onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "bold")}
            >
              <BoldIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.bold")}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isItalic ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isItalic}
              aria-label={t("modal.toolbar.italic")}
              onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "italic")}
            >
              <ItalicIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.italic")}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isUnderline ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isUnderline}
              aria-label={t("modal.toolbar.underline")}
              onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "underline")}
            >
              <UnderlineIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.underline")}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isStrikethrough ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isStrikethrough}
              aria-label={t("modal.toolbar.strikethrough")}
              onClick={() =>
                editor.dispatchCommand(FORMAT_TEXT_COMMAND, "strikethrough")
              }
            >
              <StrikethroughIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.strikethrough")}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isCode ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isCode}
              aria-label={t("modal.toolbar.inlineCode")}
              onClick={() => editor.dispatchCommand(FORMAT_TEXT_COMMAND, "code")}
            >
              <Code2Icon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.inlineCode")}</TooltipContent>
      </Tooltip>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              type="button"
              variant={isLink ? "secondary" : "ghost"}
              size="icon-xs"
              aria-pressed={isLink}
              aria-label={t("modal.toolbar.link")}
              onClick={() => editor.dispatchCommand(OPEN_LINK_EDITOR_COMMAND, undefined)}
            >
              <LinkIcon className="size-3.5" aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent side="top">{t("modal.toolbar.link")}</TooltipContent>
      </Tooltip>
    </div>,
    anchorElem,
  );
}
