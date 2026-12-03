import { useMemo } from "react";
import {
  ArchiveIcon,
  ArrowLeftIcon,
  ImageOffIcon,
  LockIcon,
  MailOpenIcon,
  ShieldCheckIcon,
  TagIcon,
  Trash2Icon,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { Separator } from "@/components/ui/separator";
import { toast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { getUrgencyMeta } from "@/lib/format";
import { buildSandboxedPreviewSrcDoc } from "@/lib/sandbox-preview-doc";
import { useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import type { PreviewMessage } from "./preview-messages";

export interface ReadingPaneProps {
  message: PreviewMessage | null;
  showBackButton?: boolean;
  onBackToList?: () => void;
}

export function ReadingPane({
  message,
  showBackButton = false,
  onBackToList,
}: ReadingPaneProps) {
  const { resolvedTheme } = useTheme();

  const srcDoc = useMemo(() => {
    if (!message) {
      return "";
    }
    return buildSandboxedPreviewSrcDoc(message, resolvedTheme);
  }, [message, resolvedTheme]);

  if (!message) {
    return (
      <section
        aria-label="邮件阅读区"
        className="flex h-full min-h-0 flex-col items-center justify-center bg-background p-6"
      >
        <Empty className="border-0">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <MailOpenIcon className="size-5" aria-hidden="true" />
            </EmptyMedia>
            <EmptyTitle className="text-sm">选择一封邮件开始安全阅读</EmptyTitle>
            <EmptyDescription className="text-xs">
              所有 HTML 正文均在严格最小权限的零脚本沙盒容器中隔离渲染。
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      </section>
    );
  }

  const urgency = getUrgencyMeta(message.urgency);
  const senderInitial = message.fromName.slice(0, 1).toUpperCase();

  const notifyPhase2Action = (label: string, detail: string) => {
    toast.add({
      type: "info",
      title: label,
      description: detail,
    });
  };

  return (
    <section
      aria-label="安全沙盒邮件阅读区"
      className="flex h-full min-h-0 flex-col bg-background"
    >
      {/* Top Action Bar */}
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border px-4 py-2">
        <div className="flex min-w-0 items-center gap-2">
          {showBackButton && onBackToList && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={onBackToList}
              className="h-7 gap-1 px-2 text-xs"
            >
              <ArrowLeftIcon className="size-3.5" aria-hidden="true" />
              返回列表
            </Button>
          )}
          <Badge
            variant="outline"
            className={cn("h-5 rounded-sm px-1.5 text-[11px]", urgency.badgeClass)}
          >
            {urgency.shortLabel} · {urgency.zhLabel}
          </Badge>
          <span className="truncate text-xs text-muted-foreground">
            {message.categoryName} · {message.triageSourceLabel}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="调整分类与提醒方式（占位）"
                  onClick={() =>
                    notifyPhase2Action(
                      "分类与实时性标记（Phase 3A 接入）",
                      "将支持独立指定下次归类与 Instant / Digest / Silent，并选择固化 L0 规则或写入纠错记忆。",
                    )
                  }
                />
              }
            >
              <TagIcon className="size-3.5" aria-hidden="true" />
            </TooltipTrigger>
            <TooltipContent>调整分类与提醒方式</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="归档（占位）"
                  onClick={() =>
                    notifyPhase2Action(
                      "归档队列（Phase 2 接入）",
                      "写操作将经持久化幂等 mutation_queue 由 tuulik-daemon 异步回写远端邮局。",
                    )
                  }
                />
              }
            >
              <ArchiveIcon className="size-3.5" aria-hidden="true" />
            </TooltipTrigger>
            <TooltipContent>归档</TooltipContent>
          </Tooltip>

          <Tooltip>
            <TooltipTrigger
              render={
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  aria-label="移至垃圾箱（占位）"
                  onClick={() =>
                    notifyPhase2Action(
                      "可逆移至垃圾箱（Phase 4A 接入）",
                      "批量或永久删除均须通过 CleanupGuard 白名单/星标护栏与 Mark-and-Review 确认。",
                    )
                  }
                />
              }
            >
              <Trash2Icon className="size-3.5" aria-hidden="true" />
            </TooltipTrigger>
            <TooltipContent>移至垃圾箱</TooltipContent>
          </Tooltip>
        </div>
      </div>

      {/* Message Metadata Header */}
      <header className="shrink-0 space-y-2.5 border-b border-border px-5 py-3.5">
        <h2 className="text-base font-semibold leading-snug tracking-tight text-foreground">
          {message.subject}
        </h2>

        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 items-center gap-2.5">
            <span
              aria-hidden="true"
              className="flex size-8 shrink-0 items-center justify-center rounded-full border border-border bg-muted text-xs font-semibold text-foreground"
            >
              {senderInitial}
            </span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-baseline gap-1.5">
                <span className="truncate text-sm font-medium text-foreground">
                  {message.fromName}
                </span>
                <span className="truncate text-xs text-muted-foreground">
                  &lt;{message.fromEmail}&gt;
                </span>
              </div>
              <p className="truncate text-xs text-muted-foreground">
                收件账号：{message.accountEmail}
              </p>
            </div>
          </div>

          <time className="text-xs tabular-nums text-muted-foreground">
            {message.receivedLabel}
          </time>
        </div>
      </header>

      {/* Remote Images Blocked Security Banner Placeholder */}
      <div
        role="status"
        aria-label="远程图片已阻断提示"
        className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-amber-500/25 bg-amber-500/8 px-4 py-2 text-xs text-amber-900 dark:border-amber-400/20 dark:bg-amber-400/10 dark:text-amber-200"
      >
        <div className="flex min-w-0 items-center gap-2">
          <ImageOffIcon className="size-3.5 shrink-0" aria-hidden="true" />
          <span className="truncate">
            已默认阻断远程图片与 1×1 追踪像素
            {message.blockedImageCount > 0
              ? `（本封拦截 ${message.blockedImageCount} 处外部资源占位）`
              : "（零信任隐私阅读保护已开启）"}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          <Button
            type="button"
            variant="outline"
            size="xs"
            onClick={() =>
              notifyPhase2Action(
                "按需加载远程图片（Phase 2 协议占位）",
                "后端接入 tuulik-mail://?allow_remote=1 后将仅放宽当前邮件 img-src，始终禁止脚本执行。",
              )
            }
            className="h-6 border-amber-600/30 bg-background/80 px-2 text-[11px] text-amber-950 hover:bg-background dark:border-amber-400/30 dark:text-amber-100"
          >
            加载远程图片
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onClick={() =>
              notifyPhase2Action(
                "信任此发件人（Phase 2 持久化占位）",
                `将在后端白名单记录发件人 ${message.fromEmail} 的远图策略，当前预览维持严格拦截。`,
              )
            }
            className="h-6 px-2 text-[11px] text-amber-900 hover:bg-amber-500/15 dark:text-amber-200"
          >
            信任此发件人
          </Button>
        </div>
      </div>

      {/* Strict Least-Privilege Sandboxed Iframe Container */}
      <div className="relative flex min-h-0 flex-1 flex-col bg-background">
        <iframe
          sandbox=""
          title={`安全沙盒邮件正文：${message.subject}`}
          srcDoc={srcDoc}
          referrerPolicy="no-referrer"
          className="h-full w-full flex-1 border-0 bg-background"
        />
      </div>

      {/* Security Sandbox Footer */}
      <Separator />
      <footer className="flex shrink-0 items-center justify-between gap-2 bg-muted/30 px-4 py-1.5 text-[11px] text-muted-foreground">
        <span className="flex items-center gap-1.5 truncate">
          <LockIcon className="size-3 shrink-0 text-emerald-600 dark:text-emerald-400" aria-hidden="true" />
          <span className="truncate">
            最小权限沙盒隔离：<code className="font-mono text-[10px]">sandbox=&quot;&quot;</code> · 禁止脚本与同源访问
          </span>
        </span>
        <span className="hidden shrink-0 items-center gap-1 sm:inline-flex">
          <ShieldCheckIcon className="size-3" aria-hidden="true" />
          Phase 2 接入 tuulik-mail://
        </span>
      </footer>
    </section>
  );
}
