import {
  memo,
  useCallback,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { $createCodeNode } from "@lexical/code";
import {
  INSERT_CHECK_LIST_COMMAND,
  INSERT_ORDERED_LIST_COMMAND,
  INSERT_UNORDERED_LIST_COMMAND,
} from "@lexical/list";
import { useLexicalComposerContext } from "@lexical/react/LexicalComposerContext";
import { INSERT_HORIZONTAL_RULE_COMMAND } from "@lexical/react/LexicalHorizontalRuleNode";
import {
  LexicalTypeaheadMenuPlugin,
  MenuOption,
  useBasicTypeaheadTriggerMatch,
} from "@lexical/react/LexicalTypeaheadMenuPlugin";
import { $createHeadingNode, $createQuoteNode } from "@lexical/rich-text";
import { $setBlocksType } from "@lexical/selection";
import { INSERT_TABLE_COMMAND } from "@lexical/table";
import {
  $createParagraphNode,
  $getSelection,
  $isRangeSelection,
  COMMAND_PRIORITY_HIGH,
  FORMAT_ELEMENT_COMMAND,
  KEY_ESCAPE_COMMAND,
  type ElementFormatType,
  type LexicalEditor,
  type TextNode,
} from "lexical";
import {
  AlignCenterIcon,
  AlignLeftIcon,
  AlignRightIcon,
  CheckSquareIcon,
  Code2Icon,
  Heading1Icon,
  Heading2Icon,
  Heading3Icon,
  ListIcon,
  ListOrderedIcon,
  MinusIcon,
  PilcrowIcon,
  QuoteIcon,
  TableIcon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { cn } from "@/lib/utils";
import type { LexicalEditorMode } from "./editor-theme";

class SlashCommandOption extends MenuOption {
  title: string;
  description: string;
  shortcut?: string;
  iconElement: ReactNode;
  keywords: string[];
  onSelect: (queryString: string) => void;

  constructor(
    title: string,
    options: {
      description: string;
      shortcut?: string;
      icon: ReactNode;
      keywords: string[];
      onSelect: (queryString: string) => void;
    },
  ) {
    super(title);
    this.title = title;
    this.description = options.description;
    this.shortcut = options.shortcut;
    this.iconElement = options.icon;
    this.keywords = options.keywords;
    this.onSelect = options.onSelect;
  }
}

function getDynamicTableOptions(
  editor: LexicalEditor,
  queryString: string,
  t: TFunction<"composer">,
): SlashCommandOption[] {
  const match = queryString.match(/^([1-9]\d?)(?:\s*[xX*×]\s*([1-9]\d?))?$/);
  if (!match) {
    return [];
  }
  const rows = Math.min(10, Math.max(1, Number(match[1])));
  const cols = match[2] ? Math.min(10, Math.max(1, Number(match[2]))) : rows;
  return [
    new SlashCommandOption(
      t("modal.slashCommands.dynamicTableTitle", { rows, cols }),
      {
        description: t("modal.slashCommands.tableDesc"),
        icon: <TableIcon className="size-4" aria-hidden="true" />,
        keywords: ["table", "表格", `${rows}x${cols}`],
        onSelect: () => {
          editor.dispatchCommand(INSERT_TABLE_COMMAND, {
            columns: String(cols),
            rows: String(rows),
          });
        },
      },
    ),
  ];
}

function getBaseSlashOptions(
  editor: LexicalEditor,
  t: TFunction<"composer">,
  mode: LexicalEditorMode,
): SlashCommandOption[] {
  const isPromptMode = mode === "prompt";
  const applyAlignment = (format: ElementFormatType) => {
    editor.dispatchCommand(FORMAT_ELEMENT_COMMAND, format);
  };

  const items: SlashCommandOption[] = [
    new SlashCommandOption(t("modal.slashCommands.paragraphTitle"), {
      description: t("modal.slashCommands.paragraphDesc"),
      icon: <PilcrowIcon className="size-4" aria-hidden="true" />,
      keywords: ["paragraph", "text", "p", "normal", "正文", "段落"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            $setBlocksType(selection, () => $createParagraphNode());
          }
        });
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.h1Title"), {
      description: t("modal.slashCommands.h1Desc"),
      shortcut: "#",
      icon: <Heading1Icon className="size-4" aria-hidden="true" />,
      keywords: ["heading", "h1", "title", "一级标题", "标题", "大标题"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            $setBlocksType(selection, () => $createHeadingNode("h1"));
          }
        });
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.h2Title"), {
      description: t("modal.slashCommands.h2Desc"),
      shortcut: "##",
      icon: <Heading2Icon className="size-4" aria-hidden="true" />,
      keywords: ["heading", "h2", "subtitle", "二级标题", "标题"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            $setBlocksType(selection, () => $createHeadingNode("h2"));
          }
        });
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.h3Title"), {
      description: t("modal.slashCommands.h3Desc"),
      shortcut: "###",
      icon: <Heading3Icon className="size-4" aria-hidden="true" />,
      keywords: ["heading", "h3", "三级标题", "小标题", "标题"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            $setBlocksType(selection, () => $createHeadingNode("h3"));
          }
        });
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.bulletTitle"), {
      description: t("modal.slashCommands.bulletDesc"),
      shortcut: "-",
      icon: <ListIcon className="size-4" aria-hidden="true" />,
      keywords: ["bullet", "ul", "list", "无序列表", "列表", "项目符号"],
      onSelect: () => {
        editor.dispatchCommand(INSERT_UNORDERED_LIST_COMMAND, undefined);
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.numberTitle"), {
      description: t("modal.slashCommands.numberDesc"),
      shortcut: "1.",
      icon: <ListOrderedIcon className="size-4" aria-hidden="true" />,
      keywords: ["number", "ol", "ordered", "list", "有序列表", "编号列表"],
      onSelect: () => {
        editor.dispatchCommand(INSERT_ORDERED_LIST_COMMAND, undefined);
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.quoteTitle"), {
      description: t("modal.slashCommands.quoteDesc"),
      shortcut: ">",
      icon: <QuoteIcon className="size-4" aria-hidden="true" />,
      keywords: ["quote", "blockquote", "引用"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            $setBlocksType(selection, () => $createQuoteNode());
          }
        });
      },
    }),
    new SlashCommandOption(t("modal.slashCommands.codeTitle"), {
      description: t("modal.slashCommands.codeDesc"),
      shortcut: "```",
      icon: <Code2Icon className="size-4" aria-hidden="true" />,
      keywords: ["code", "codeblock", "pre", "代码", "代码块"],
      onSelect: () => {
        editor.update(() => {
          const selection = $getSelection();
          if ($isRangeSelection(selection)) {
            if (selection.isCollapsed()) {
              $setBlocksType(selection, () => $createCodeNode());
            } else {
              const textContent = selection.getTextContent();
              const codeNode = $createCodeNode();
              selection.insertNodes([codeNode]);
              codeNode.selectEnd();
              const nextSelection = $getSelection();
              if ($isRangeSelection(nextSelection)) {
                nextSelection.insertRawText(textContent);
              }
            }
          }
        });
      },
    }),
  ];

  if (!isPromptMode) {
    items.push(
      new SlashCommandOption(t("modal.slashCommands.checkTitle"), {
        description: t("modal.slashCommands.checkDesc"),
        shortcut: "[]",
        icon: <CheckSquareIcon className="size-4" aria-hidden="true" />,
        keywords: ["check", "checklist", "todo", "task", "待办", "清单", "复选框"],
        onSelect: () => {
          editor.dispatchCommand(INSERT_CHECK_LIST_COMMAND, undefined);
        },
      }),
      new SlashCommandOption(t("modal.slashCommands.dividerTitle"), {
        description: t("modal.slashCommands.dividerDesc"),
        shortcut: "---",
        icon: <MinusIcon className="size-4" aria-hidden="true" />,
        keywords: ["divider", "hr", "rule", "line", "分割线", "横线"],
        onSelect: () => {
          editor.dispatchCommand(INSERT_HORIZONTAL_RULE_COMMAND, undefined);
        },
      }),
      new SlashCommandOption(t("modal.slashCommands.tableTitle"), {
        description: t("modal.slashCommands.tableDesc"),
        icon: <TableIcon className="size-4" aria-hidden="true" />,
        keywords: ["table", "grid", "表格", "3x3"],
        onSelect: () => {
          editor.dispatchCommand(INSERT_TABLE_COMMAND, {
            columns: "3",
            rows: "3",
          });
        },
      }),
      new SlashCommandOption(t("modal.slashCommands.alignLeftTitle"), {
        description: t("modal.slashCommands.alignLeftDesc"),
        icon: <AlignLeftIcon className="size-4" aria-hidden="true" />,
        keywords: ["align", "left", "左对齐"],
        onSelect: () => applyAlignment("left"),
      }),
      new SlashCommandOption(t("modal.slashCommands.alignCenterTitle"), {
        description: t("modal.slashCommands.alignCenterDesc"),
        icon: <AlignCenterIcon className="size-4" aria-hidden="true" />,
        keywords: ["align", "center", "居中", "居中对齐"],
        onSelect: () => applyAlignment("center"),
      }),
      new SlashCommandOption(t("modal.slashCommands.alignRightTitle"), {
        description: t("modal.slashCommands.alignRightDesc"),
        icon: <AlignRightIcon className="size-4" aria-hidden="true" />,
        keywords: ["align", "right", "右对齐"],
        onSelect: () => applyAlignment("right"),
      }),
    );
  }

  return items;
}

export interface SlashCommandPluginProps {
  anchorElem: HTMLElement | null;
  onOpenChange?: (open: boolean) => void;
  mode?: LexicalEditorMode;
}

export const SlashCommandPlugin = memo(function SlashCommandPlugin({
  anchorElem,
  onOpenChange,
  mode = "email",
}: SlashCommandPluginProps) {
  const isPromptMode = mode === "prompt";
  const { t } = useTranslation("composer");
  const [editor] = useLexicalComposerContext();
  const [queryString, setQueryString] = useState<string | null>(null);
  const [isOpen, setIsOpen] = useState(false);

  const checkForTriggerMatch = useBasicTypeaheadTriggerMatch("/", {
    allowWhitespace: false,
    minLength: 0,
  });

  const baseOptions = useMemo(
    () => getBaseSlashOptions(editor, t, mode),
    [editor, mode, t],
  );

  const options = useMemo(() => {
    if (!queryString) {
      return baseOptions;
    }
    const regex = new RegExp(
      queryString.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"),
      "i",
    );
    return [
      ...(isPromptMode ? [] : getDynamicTableOptions(editor, queryString, t)),
      ...baseOptions.filter(
        (option) =>
          regex.test(option.title) ||
          regex.test(option.description) ||
          option.keywords.some((kw) => regex.test(kw)),
      ),
    ];
  }, [baseOptions, editor, isPromptMode, queryString, t]);

  useEffect(() => {
    onOpenChange?.(isOpen);
  }, [isOpen, onOpenChange]);

  useEffect(() => {
    if (!isOpen) {
      return;
    }
    return editor.registerCommand(
      KEY_ESCAPE_COMMAND,
      (event) => {
        event?.stopPropagation();
        return false;
      },
      COMMAND_PRIORITY_HIGH,
    );
  }, [editor, isOpen]);

  const onSelectOption = useCallback(
    (
      selectedOption: SlashCommandOption,
      nodeToRemove: TextNode | null,
      closeMenu: () => void,
      matchingString: string,
    ) => {
      editor.update(() => {
        nodeToRemove?.remove();
        selectedOption.onSelect(matchingString);
        closeMenu();
      });
    },
    [editor],
  );

  return (
    <LexicalTypeaheadMenuPlugin<SlashCommandOption>
      onQueryChange={setQueryString}
      onSelectOption={onSelectOption}
      triggerFn={checkForTriggerMatch}
      options={options}
      parent={anchorElem ?? undefined}
      onOpen={() => setIsOpen(true)}
      onClose={() => setIsOpen(false)}
      menuRenderFn={(
        anchorElementRef,
        { selectedIndex, selectOptionAndCleanUp, setHighlightedIndex },
      ) => {
        const container = anchorElementRef.current;
        if (!container || options.length === 0) {
          return null;
        }
        return createPortal(
          <div
            role="listbox"
            data-testid="lexical-slash-menu"
            aria-label={t("modal.slashCommands.menuAria")}
            className="z-50 max-h-72 w-64 overflow-y-auto rounded-lg border border-border bg-popover p-1 text-popover-foreground shadow-lg"
          >
            {options.map((option, index) => {
              const isSelected = selectedIndex === index;
              return (
                <button
                  key={option.key}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  ref={(el) => option.setRefElement(el)}
                  onMouseDown={(event) => event.preventDefault()}
                  onMouseEnter={() => setHighlightedIndex(index)}
                  onClick={() => {
                    setHighlightedIndex(index);
                    selectOptionAndCleanUp(option);
                  }}
                  className={cn(
                    "flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left text-xs transition-colors",
                    isSelected
                      ? "bg-accent text-accent-foreground"
                      : "hover:bg-accent/60",
                  )}
                >
                  <span className="flex size-7 shrink-0 items-center justify-center rounded border border-border/70 bg-background text-muted-foreground">
                    {option.iconElement}
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium text-foreground">
                      {option.title}
                    </span>
                    <span className="block truncate text-[11px] text-muted-foreground">
                      {option.description}
                    </span>
                  </span>
                  {option.shortcut && (
                    <kbd className="shrink-0 rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">
                      {option.shortcut}
                    </kbd>
                  )}
                </button>
              );
            })}
          </div>,
          container,
        );
      }}
    />
  );
});
