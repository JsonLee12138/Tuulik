import { CodeHighlightNode, CodeNode } from "@lexical/code";
import {
  AutoLinkNode,
  createLinkMatcherWithRegExp,
  LinkNode,
} from "@lexical/link";
import { ListItemNode, ListNode } from "@lexical/list";
import {
  BOLD_ITALIC_STAR,
  BOLD_STAR,
  CHECK_LIST,
  CODE,
  HEADING,
  INLINE_CODE,
  ITALIC_STAR,
  ORDERED_LIST,
  QUOTE,
  STRIKETHROUGH,
  TRANSFORMERS,
  UNORDERED_LIST,
  type ElementTransformer,
  type Transformer,
} from "@lexical/markdown";
import {
  $createHorizontalRuleNode,
  $isHorizontalRuleNode,
  HorizontalRuleNode,
} from "@lexical/react/LexicalHorizontalRuleNode";
import { HeadingNode, QuoteNode } from "@lexical/rich-text";
import { TableCellNode, TableNode, TableRowNode } from "@lexical/table";
import {
  createCommand,
  type EditorThemeClasses,
  type Klass,
  type LexicalNode,
} from "lexical";

export type LexicalEditorMode = "email" | "prompt";

export const TUULIK_HYDRATE_TAG = "tuulik-hydrate";

/**
 * Matches Rust `estimate_text_tokens` / `estimate_tokens`:
 * non-ASCII chars count as 2 tokens each; ASCII bytes count as `ceil(bytes / 4)`.
 */
export function estimateProfileTokens(text: string): number {
  if (!text) {
    return 0;
  }
  let asciiBytes = 0;
  let nonAsciiTokens = 0;
  for (const ch of text) {
    const cp = ch.codePointAt(0) ?? 0;
    if (cp <= 0x7f) {
      asciiBytes += 1;
    } else {
      nonAsciiTokens += 2;
    }
  }
  return nonAsciiTokens + Math.ceil(asciiBytes / 4);
}

export type EmailBlockType =
  | "paragraph"
  | "h1"
  | "h2"
  | "h3"
  | "bullet"
  | "number"
  | "check"
  | "quote"
  | "code";

export const OPEN_LINK_EDITOR_COMMAND = createCommand<void>(
  "TUULIK_OPEN_LINK_EDITOR_COMMAND",
);

export const EMAIL_EDITOR_THEME: EditorThemeClasses = {
  paragraph: "tuulik-lexical-paragraph",
  heading: {
    h1: "tuulik-lexical-h1",
    h2: "tuulik-lexical-h2",
    h3: "tuulik-lexical-h3",
  },
  quote: "tuulik-lexical-quote",
  code: "tuulik-lexical-code",
  hr: "tuulik-lexical-hr",
  table: "tuulik-lexical-table",
  tableCell: "tuulik-lexical-table-cell",
  tableCellHeader: "tuulik-lexical-table-cell-header",
  tableCellSelected: "tuulik-lexical-table-cell-selected",
  list: {
    ul: "tuulik-lexical-ul",
    ol: "tuulik-lexical-ol",
    checklist: "tuulik-lexical-checklist",
    listitem: "tuulik-lexical-listitem",
    listitemChecked: "tuulik-lexical-listitem-checked",
    listitemUnchecked: "tuulik-lexical-listitem-unchecked",
    nested: {
      listitem: "tuulik-lexical-nested-listitem",
    },
  },
  link: "tuulik-lexical-link",
  text: {
    bold: "font-semibold",
    italic: "tuulik-lexical-italic italic",
    underline: "underline",
    strikethrough: "line-through",
    underlineStrikethrough: "underline line-through",
    code: "rounded bg-muted px-1 py-0.5 font-mono text-[12px]",
  },
};

export const EMAIL_EDITOR_NODES: Array<Klass<LexicalNode>> = [
  HeadingNode,
  QuoteNode,
  ListNode,
  ListItemNode,
  CodeNode,
  CodeHighlightNode,
  LinkNode,
  AutoLinkNode,
  HorizontalRuleNode,
  TableNode,
  TableCellNode,
  TableRowNode,
];

const HR_MARKDOWN_TRANSFORMER: ElementTransformer = {
  dependencies: [HorizontalRuleNode],
  export: (node: LexicalNode) => {
    return $isHorizontalRuleNode(node) ? "***" : null;
  },
  regExp: /^(---|\*\*\*|___)\s?$/,
  replace: (parentNode, _1, _2, isImport) => {
    const line = $createHorizontalRuleNode();
    if (isImport || parentNode.getNextSibling() != null) {
      parentNode.replace(line);
    } else {
      parentNode.insertBefore(line);
    }
    line.selectNext();
  },
  type: "element",
};

export const PROMPT_EDITOR_NODES: Array<Klass<LexicalNode>> = [
  HeadingNode,
  QuoteNode,
  ListNode,
  ListItemNode,
  CodeNode,
  CodeHighlightNode,
];

export const EMAIL_MARKDOWN_TRANSFORMERS: Array<Transformer> = [
  HR_MARKDOWN_TRANSFORMER,
  CHECK_LIST,
  ...TRANSFORMERS,
];

// Exclude link, checklist, HR, table, and `*_UNDERSCORE` transformers so
// sender addresses / identifiers containing underscores stay literal.
export const PROMPT_MARKDOWN_TRANSFORMERS: Array<Transformer> = [
  HEADING,
  QUOTE,
  CODE,
  UNORDERED_LIST,
  ORDERED_LIST,
  BOLD_ITALIC_STAR,
  BOLD_STAR,
  ITALIC_STAR,
  STRIKETHROUGH,
  INLINE_CODE,
];

const SAFE_URL_PATTERN =
  /^((https?:|mailto:|tel:)|[^a-z]*([a-z0-9-]+\.)+[a-z]{2,})/i;
const DANGEROUS_URL_PATTERN = /^\s*(javascript|vbscript|data):/i;

export function sanitizeLinkUrl(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) {
    return "";
  }
  if (DANGEROUS_URL_PATTERN.test(trimmed)) {
    return null;
  }
  if (/^(https?:|mailto:|tel:)/i.test(trimmed)) {
    return trimmed;
  }
  if (/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(trimmed)) {
    return `mailto:${trimmed}`;
  }
  if (SAFE_URL_PATTERN.test(trimmed)) {
    return `https://${trimmed}`;
  }
  return null;
}

export function validateUrl(url: string): boolean {
  if (DANGEROUS_URL_PATTERN.test(url)) {
    return false;
  }
  return /^(https?:|mailto:|tel:)/i.test(url.trim());
}

const URL_REGEX =
  /((https?:\/\/(www\.)?)|(www\.))[-a-zA-Z0-9@:%._+~#=]{1,256}\.[a-zA-Z0-9()]{1,6}\b([-a-zA-Z0-9()@:%_+.~#?&//=]*)(?<![-.+():%])/;

const EMAIL_REGEX =
  /(([^<>()[\]\\.,;:\s@"]+(\.[^<>()[\]\\.,;:\s@"]+)*)|(".+"))@((\[[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\])|(([a-zA-Z\-0-9]+\.)+[a-zA-Z]{2,}))/;

export const AUTO_LINK_MATCHERS = [
  createLinkMatcherWithRegExp(URL_REGEX, (text) => {
    return text.startsWith("http") ? text : `https://${text}`;
  }),
  createLinkMatcherWithRegExp(EMAIL_REGEX, (text) => {
    return `mailto:${text}`;
  }),
];
