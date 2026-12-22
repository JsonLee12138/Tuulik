import * as React from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { requestExternalLinkAction } from "@/lib/external-link-preference";
import { isString } from "@/lib/utils";
import { splitOtpPlaceholders } from "./assistant-stream-reducer";
import { OtpEchoChip } from "./otp-echo-chip";

export interface AssistantMarkdownProps {
  content: string;
  maskOtpInDisplay: boolean;
}

function stripA2uiFencedBlocks(raw: string): string {
  return raw.replace(/```a2ui[\s\S]*?```/g, "").trim();
}

function renderTextWithOtpChips(text: string, maskOtpInDisplay: boolean): React.ReactNode {
  const parts = splitOtpPlaceholders(text);

  if (parts.length === 1 && parts[0]?.kind === "text") {
    return text;
  }

  return parts.map((seg, idx) =>
    seg.kind === "otp" && seg.messageId ? (
      <OtpEchoChip
        key={`${seg.messageId}-${idx}`}
        messageId={seg.messageId}
        maskOtpInDisplay={maskOtpInDisplay}
      />
    ) : (
      <React.Fragment key={idx}>{seg.value}</React.Fragment>
    ),
  );
}

function renderChildrenWithOtpChips(
  children: React.ReactNode,
  maskOtpInDisplay: boolean,
): React.ReactNode {
  return React.Children.map(children, (child) => {
    if (isString(child)) {
      return renderTextWithOtpChips(child, maskOtpInDisplay);
    }

    return child;
  });
}

function createMarkdownComponents(maskOtpInDisplay: boolean): Components {
  return {
    h1: ({ children }) => (
      <h1 className="mt-2 mb-1 text-sm font-semibold text-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h1>
    ),
    h2: ({ children }) => (
      <h2 className="mt-2 mb-1 text-[13px] font-semibold text-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h2>
    ),
    h3: ({ children }) => (
      <h3 className="mt-1.5 mb-0.5 text-xs font-semibold text-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h3>
    ),
    h4: ({ children }) => (
      <h4 className="mt-1.5 mb-0.5 text-xs font-medium text-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h4>
    ),
    h5: ({ children }) => (
      <h5 className="mt-1 mb-0.5 text-xs font-medium text-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h5>
    ),
    h6: ({ children }) => (
      <h6 className="mt-1 mb-0.5 text-xs font-medium text-muted-foreground first:mt-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </h6>
    ),
    p: ({ children }) => (
      <p className="mb-1.5 break-words text-xs leading-relaxed text-foreground last:mb-0">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </p>
    ),
    ul: ({ children }) => (
      <ul className="mb-1.5 list-disc space-y-0.5 pl-4 text-xs leading-relaxed last:mb-0">
        {children}
      </ul>
    ),
    ol: ({ children }) => (
      <ol className="mb-1.5 list-decimal space-y-0.5 pl-4 text-xs leading-relaxed last:mb-0">
        {children}
      </ol>
    ),
    li: ({ children }) => (
      <li className="break-words">{renderChildrenWithOtpChips(children, maskOtpInDisplay)}</li>
    ),
    blockquote: ({ children }) => (
      <blockquote className="my-1.5 border-l-2 border-border pl-2.5 text-xs text-muted-foreground">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </blockquote>
    ),
    strong: ({ children }) => (
      <strong className="font-semibold text-foreground">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </strong>
    ),
    em: ({ children }) => (
      <em className="italic">{renderChildrenWithOtpChips(children, maskOtpInDisplay)}</em>
    ),
    del: ({ children }) => (
      <del className="line-through text-muted-foreground">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </del>
    ),
    hr: () => <hr className="my-2 border-border/70" />,
    a: ({ href, children }) => {
      const safeHref = isString(href) && href.trim().length > 0 ? href.trim() : null;

      return (
        <a
          href={safeHref ?? undefined}
          rel="noopener noreferrer"
          title={safeHref ?? undefined}
          onClick={(event) => {
            event.preventDefault();

            if (safeHref) {
              requestExternalLinkAction(safeHref);
            }
          }}
          className="break-all text-primary underline decoration-primary/50 underline-offset-2 hover:decoration-primary"
        >
          {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
        </a>
      );
    },
    pre: ({ children }) => (
      <pre className="my-1.5 overflow-x-auto rounded-lg border border-border/60 bg-muted/60 p-2 font-mono text-[11px] leading-relaxed text-foreground last:mb-0">
        {children}
      </pre>
    ),
    code: ({ className, children }) => {
      const isBlock = isString(className) && className.includes("language-");

      if (isBlock) {
        return <code className="font-mono text-[11px]">{children}</code>;
      }

      return (
        <code className="rounded bg-muted/80 px-1 py-0.5 font-mono text-[11px] text-foreground">
          {children}
        </code>
      );
    },
    table: ({ children }) => (
      <div className="my-1.5 overflow-x-auto rounded-md border border-border/60 last:mb-0">
        <table className="w-full border-collapse text-[11px]">{children}</table>
      </div>
    ),
    thead: ({ children }) => <thead className="bg-muted/60">{children}</thead>,
    th: ({ children }) => (
      <th className="border-b border-border/60 px-2 py-1 text-left font-semibold text-foreground">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </th>
    ),
    td: ({ children }) => (
      <td className="border-b border-border/40 px-2 py-1 text-foreground">
        {renderChildrenWithOtpChips(children, maskOtpInDisplay)}
      </td>
    ),
  };
}

export function AssistantMarkdown({ content, maskOtpInDisplay }: AssistantMarkdownProps) {
  const cleaned = React.useMemo(() => stripA2uiFencedBlocks(content), [content]);

  const components = React.useMemo(
    () => createMarkdownComponents(maskOtpInDisplay),
    [maskOtpInDisplay],
  );

  if (!cleaned) {
    return null;
  }

  return (
    <div className="space-y-1 text-xs leading-relaxed text-foreground">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {cleaned}
      </ReactMarkdown>
    </div>
  );
}
