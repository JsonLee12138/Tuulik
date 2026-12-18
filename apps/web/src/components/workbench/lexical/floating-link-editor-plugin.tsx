import {
  memo,
  useCallback,
  useEffect,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { createPortal } from "react-dom";
import {
  $createLinkNode,
  $isAutoLinkNode,
  $isLinkNode,
  TOGGLE_LINK_COMMAND,
} from "@lexical/link";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { $findMatchingParent, mergeRegister } from "@lexical/utils";
import {
  $createTextNode,
  $getRoot,
  $getSelection,
  $isRangeSelection,
  $setSelection,
  COMMAND_PRIORITY_HIGH,
  COMMAND_PRIORITY_LOW,
  KEY_DOWN_COMMAND,
  SELECTION_CHANGE_COMMAND,
  type BaseSelection,
} from "lexical";
import {
  CheckIcon,
  ExternalLinkIcon,
  PencilIcon,
  UnlinkIcon,
  XIcon,
} from "@animateicons/react/lucide";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { OPEN_LINK_EDITOR_COMMAND, sanitizeLinkUrl } from "./editor-theme";

function getSelectedNode(selection: BaseSelection | null) {
  if (!$isRangeSelection(selection)) {
    return null;
  }
  const anchorNode = selection.anchor.getNode();
  const focusNode = selection.focus.getNode();
  if (anchorNode === focusNode) {
    return anchorNode;
  }
  return selection.isBackward() ? focusNode : anchorNode;
}

export interface FloatingLinkEditorPluginProps {
  anchorElem: HTMLElement | null;
  onEditModeChange?: (editing: boolean) => void;
}

export const FloatingLinkEditorPlugin = memo(function FloatingLinkEditorPlugin({
  anchorElem,
  onEditModeChange,
}: FloatingLinkEditorPluginProps) {
  const { t } = useTranslation("composer");
  const [editor] = useLexicalComposerContext();
  const editorContainerRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const lastSelectionRef = useRef<BaseSelection | null>(null);
  const positionRafRef = useRef<number | null>(null);

  const [isVisible, setIsVisible] = useState(false);
  const [isEditMode, setIsEditMode] = useState(false);
  const isEditModeRef = useRef(isEditMode);
  const [linkUrl, setLinkUrl] = useState("");
  const [draftUrl, setDraftUrl] = useState("https://");
  const [urlError, setUrlError] = useState<string | null>(null);
  const [coords, setCoords] = useState<{ top: number; left: number }>({
    top: 0,
    left: 0,
  });
  const applyIcon = useAnimatedIcon({ initial: true, hover: true });
  const cancelIcon = useAnimatedIcon({ initial: true, hover: true });
  const openLinkIcon = useAnimatedIcon({ initial: true, hover: true });
  const editIcon = useAnimatedIcon({ initial: true, hover: true });
  const removeIcon = useAnimatedIcon({ initial: true, hover: true });

  useEffect(() => {
    isEditModeRef.current = isEditMode;
  }, [isEditMode]);

  useEffect(() => {
    return () => {
      if (positionRafRef.current !== null) {
        cancelAnimationFrame(positionRafRef.current);
      }
    };
  }, []);

  useEffect(() => {
    onEditModeChange?.(isVisible && isEditMode);
  }, [isEditMode, isVisible, onEditModeChange]);

  const positionFloatingElement = useCallback((anchor: HTMLElement) => {
    if (positionRafRef.current !== null) {
      cancelAnimationFrame(positionRafRef.current);
    }
    positionRafRef.current = requestAnimationFrame(() => {
      positionRafRef.current = null;
      const nativeSelection = window.getSelection();
      if (!nativeSelection || nativeSelection.rangeCount === 0) {
        return;
      }
      const domRange = nativeSelection.getRangeAt(0);
      let rect =
        typeof domRange.getBoundingClientRect === "function"
          ? domRange.getBoundingClientRect()
          : new DOMRect(0, 0, 0, 0);
      if (rect.width === 0 && rect.height === 0) {
        const focusEl =
          nativeSelection.focusNode instanceof HTMLElement
            ? nativeSelection.focusNode
            : nativeSelection.focusNode?.parentElement;
        if (focusEl) {
          rect = focusEl.getBoundingClientRect();
        }
      }
      const anchorRect = anchor.getBoundingClientRect();
      const rawTop = rect.bottom - anchorRect.top + 8;
      const rawLeft = rect.left - anchorRect.left;
      const maxLeft = Math.max(8, anchorRect.width - 288);
      const nextTop = Math.round(Math.max(8, rawTop));
      const nextLeft = Math.round(Math.min(Math.max(8, rawLeft), maxLeft));
      setCoords((prev) =>
        prev.top === nextTop && prev.left === nextLeft
          ? prev
          : { top: nextTop, left: nextLeft },
      );
    });
  }, []);

  const syncLinkSelection = useCallback(() => {
    if (!anchorElem) {
      return;
    }
    const selection = $getSelection();
    if ($isRangeSelection(selection)) {
      const node = getSelectedNode(selection);
      const linkParent = node
        ? $findMatchingParent(node, (parent) => $isLinkNode(parent))
        : null;
      const autoLinkParent = node
        ? $findMatchingParent(node, (parent) => $isAutoLinkNode(parent))
        : null;
      const targetNode = linkParent ?? autoLinkParent;
      if (targetNode) {
        lastSelectionRef.current = selection.clone();
        const currentUrl = targetNode.getURL();
        setLinkUrl(currentUrl);
        if (!isEditModeRef.current) {
          setDraftUrl(currentUrl);
        }
        setIsVisible(true);
        positionFloatingElement(anchorElem);
        return;
      }
    }
    if (!isEditModeRef.current) {
      setIsVisible(false);
    }
  }, [anchorElem, positionFloatingElement]);

  useEffect(() => {
    return mergeRegister(
      editor.registerUpdateListener(({ editorState }) => {
        editorState.read(() => {
          syncLinkSelection();
        });
      }),
      editor.registerCommand(
        SELECTION_CHANGE_COMMAND,
        () => {
          syncLinkSelection();
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
      editor.registerCommand(
        OPEN_LINK_EDITOR_COMMAND,
        () => {
          if (!anchorElem) {
            return false;
          }
          editor.getEditorState().read(() => {
            const selection = $getSelection();
            if ($isRangeSelection(selection)) {
              lastSelectionRef.current = selection.clone();
            }
            const node = getSelectedNode(selection);
            const linkParent = node
              ? $findMatchingParent(
                  node,
                  (parent) => $isLinkNode(parent) || $isAutoLinkNode(parent),
                )
              : null;
            const currentUrl =
              linkParent && ($isLinkNode(linkParent) || $isAutoLinkNode(linkParent))
                ? linkParent.getURL()
                : "";
            setLinkUrl(currentUrl);
            setDraftUrl(currentUrl || "https://");
            setUrlError(null);
            setIsVisible(true);
            setIsEditMode(true);
            positionFloatingElement(anchorElem);
          });
          return true;
        },
        COMMAND_PRIORITY_HIGH,
      ),
      editor.registerCommand(
        KEY_DOWN_COMMAND,
        (event) => {
          if (
            event &&
            (event.metaKey || event.ctrlKey) &&
            event.key.toLowerCase() === "k"
          ) {
            event.preventDefault();
            editor.dispatchCommand(OPEN_LINK_EDITOR_COMMAND, undefined);
            return true;
          }
          return false;
        },
        COMMAND_PRIORITY_LOW,
      ),
    );
  }, [anchorElem, editor, positionFloatingElement, syncLinkSelection]);

  useEffect(() => {
    if (isVisible && isEditMode) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [isEditMode, isVisible]);

  const handleSubmit = useCallback(() => {
    const sanitized = sanitizeLinkUrl(draftUrl);
    if (sanitized === null) {
      setUrlError(t("modal.linkEditor.invalidUrl"));
      return;
    }
    setUrlError(null);
    editor.update(() => {
      let selection = $getSelection();
      if (!$isRangeSelection(selection) && lastSelectionRef.current) {
        $setSelection(lastSelectionRef.current.clone());
        selection = $getSelection();
      }
      if (!$isRangeSelection(selection)) {
        $getRoot().selectEnd();
        selection = $getSelection();
      }

      if (sanitized === "") {
        editor.dispatchCommand(TOGGLE_LINK_COMMAND, null);
        return;
      }

      if ($isRangeSelection(selection) && selection.isCollapsed()) {
        const node = getSelectedNode(selection);
        const existingLink = node
          ? $findMatchingParent(
              node,
              (parent) => $isLinkNode(parent) || $isAutoLinkNode(parent),
            )
          : null;
        if (existingLink) {
          editor.dispatchCommand(TOGGLE_LINK_COMMAND, sanitized);
        } else {
          const linkNode = $createLinkNode(sanitized);
          linkNode.append($createTextNode(sanitized));
          selection.insertNodes([linkNode]);
          linkNode.selectEnd();
        }
      } else {
        editor.dispatchCommand(TOGGLE_LINK_COMMAND, sanitized);
      }
    });
    setIsEditMode(false);
    if (sanitized === "") {
      setIsVisible(false);
    } else {
      setLinkUrl(sanitized);
    }
    editor.focus();
  }, [draftUrl, editor, t]);

  const handleClose = useCallback(() => {
    setIsEditMode(false);
    setUrlError(null);
    setIsVisible(false);
    editor.focus();
  }, [editor]);

  const handleInputKeyDown = (event: ReactKeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      handleSubmit();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      handleClose();
    }
  };

  if (!anchorElem || !isVisible) {
    return null;
  }

  return createPortal(
    <div
      ref={editorContainerRef}
      data-testid="lexical-link-editor"
      style={{ top: `${coords.top}px`, left: `${coords.left}px` }}
      className="absolute z-50 w-72 rounded-lg border border-border bg-popover p-2 text-xs text-popover-foreground shadow-lg"
    >
      {isEditMode ? (
        <div className="space-y-1.5">
          <div className="flex items-center gap-1">
            <Input
              ref={inputRef}
              value={draftUrl}
              aria-label={t("modal.linkEditor.placeholder")}
              placeholder={t("modal.linkEditor.placeholder")}
              onChange={(e) => {
                setDraftUrl(e.currentTarget.value);
                setUrlError(null);
              }}
              onKeyDown={handleInputKeyDown}
              className="h-7 flex-1 text-xs"
            />
            <Button
              type="button"
              size="icon-xs"
              aria-label={t("modal.linkEditor.apply")}
              onClick={handleSubmit}
              {...applyIcon.triggerProps}
            >
              <CheckIcon size={14} className="size-3.5" {...applyIcon.iconProps} />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={t("modal.linkEditor.cancel")}
              onClick={handleClose}
              {...cancelIcon.triggerProps}
            >
              <XIcon size={14} className="size-3.5" {...cancelIcon.iconProps} />
            </Button>
          </div>
          {urlError && (
            <p className="text-[11px] text-destructive">{urlError}</p>
          )}
        </div>
      ) : (
        <div className="flex items-center justify-between gap-1.5">
          <a
            href={linkUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="flex min-w-0 flex-1 items-center gap-1 truncate font-mono text-[11px] text-primary hover:underline"
            {...openLinkIcon.triggerProps}
          >
            <span className="truncate">{linkUrl}</span>
            <ExternalLinkIcon
              size={12}
              className="size-3 shrink-0"
              {...openLinkIcon.iconProps}
            />
          </a>
          <div className="flex shrink-0 items-center gap-0.5">
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={t("modal.linkEditor.edit")}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                setDraftUrl(linkUrl);
                setIsEditMode(true);
              }}
              {...editIcon.triggerProps}
            >
              <PencilIcon size={12} className="size-3" {...editIcon.iconProps} />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon-xs"
              aria-label={t("modal.linkEditor.remove")}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                editor.update(() => {
                  if (!$isRangeSelection($getSelection()) && lastSelectionRef.current) {
                    $setSelection(lastSelectionRef.current.clone());
                  }
                  editor.dispatchCommand(TOGGLE_LINK_COMMAND, null);
                });
                setIsVisible(false);
              }}
              {...removeIcon.triggerProps}
            >
              <UnlinkIcon
                size={12}
                className="size-3 text-destructive"
                {...removeIcon.iconProps}
              />
            </Button>
          </div>
        </div>
      )}
    </div>,
    anchorElem,
  );
});
