import {
  ClockIcon,
  InboxIcon,
  MailOpenIcon,
  RefreshCwIcon,
  ReplyIcon,
} from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Skeleton } from "@/components/ui/skeleton";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  AccountSummary,
  DigestBatchMessageDto,
} from "@/services/transport";

export interface DigestBatchSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  items: DigestBatchMessageDto[];
  accounts: AccountSummary[];
  isLoading: boolean;
  error: unknown;
  onRetry: () => void;
  onOpenMessage: (item: DigestBatchMessageDto) => void;
  onQuickReplyMessage: (item: DigestBatchMessageDto) => void;
}

function formatEpochTime(epochSeconds: number): string {
  if (!Number.isFinite(epochSeconds) || epochSeconds <= 0) {
    return "刚刚";
  }
  const date = new Date(epochSeconds * 1000);
  return date.toLocaleTimeString("zh-CN", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });
}

export function DigestBatchSheet({
  open,
  onOpenChange,
  items,
  accounts,
  isLoading,
  error,
  onRetry,
  onOpenMessage,
  onQuickReplyMessage,
}: DigestBatchSheetProps) {
  const accountsById = new Map(accounts.map((acc) => [acc.id, acc]));

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="right"
        className="flex w-full flex-col gap-0 p-0 sm:max-w-lg"
      >
        <SheetHeader className="border-b border-border px-5 py-4">
          <SheetTitle className="flex items-center gap-2 text-base font-semibold">
            <InboxIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            未读邮件速览
          </SheetTitle>
          <SheetDescription className="text-xs">
            本批合并提醒包含的邮件摘要，可点击阅读全文或直接查看并回复。
          </SheetDescription>
        </SheetHeader>

        <ScrollArea className="min-h-0 flex-1 px-5 py-4">
          {isLoading ? (
            <div className="space-y-3" role="status" aria-label="正在加载邮件速览">
              <Skeleton className="h-24 w-full rounded-xl" />
              <Skeleton className="h-24 w-full rounded-xl" />
              <Skeleton className="h-24 w-full rounded-xl" />
            </div>
          ) : error ? (
            <Alert variant="destructive">
              <AlertTitle>邮件速览加载失败</AlertTitle>
              <AlertDescription className="mt-1 space-y-2">
                <p>
                  {sanitizeCredentialError(
                    error,
                    undefined,
                    "无法读取本批合并邮件，请稍后重试。",
                  )}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={onRetry}
                  className="h-8 gap-1.5 text-xs"
                >
                  <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                  重新加载
                </Button>
              </AlertDescription>
            </Alert>
          ) : items.length === 0 ? (
            <Empty className="border border-dashed border-border py-10">
              <EmptyHeader>
                <EmptyMedia variant="icon">
                  <MailOpenIcon className="size-5" aria-hidden="true" />
                </EmptyMedia>
                <EmptyTitle className="text-sm">暂无可展示的邮件</EmptyTitle>
                <EmptyDescription className="text-xs">
                  该批通知中的邮件可能已被移走、归档或清理。
                </EmptyDescription>
              </EmptyHeader>
            </Empty>
          ) : (
            <div className="space-y-3">
              {items.map((item) => {
                const account = accountsById.get(item.accountId);
                const accountLabel =
                  account?.displayName || account?.email || item.accountId;
                return (
                  <Card key={item.id} className="gap-2.5 py-3.5 shadow-none">
                    <CardHeader className="px-4 py-0">
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 space-y-1">
                          <CardTitle className="truncate text-sm font-semibold">
                            {item.subject || "（无主题）"}
                          </CardTitle>
                          <div className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                            <span className="truncate font-medium text-foreground/85">
                              {item.fromEmail}
                            </span>
                            <span aria-hidden="true">·</span>
                            <span className="truncate">{accountLabel}</span>
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-1.5">
                          {item.categoryName && (
                            <Badge variant="secondary" className="text-[11px]">
                              {item.categoryName}
                            </Badge>
                          )}
                          <span className="inline-flex items-center gap-1 text-[11px] tabular-nums text-muted-foreground">
                            <ClockIcon className="size-3" aria-hidden="true" />
                            {formatEpochTime(item.enqueuedAt)}
                          </span>
                        </div>
                      </div>
                    </CardHeader>

                    <CardContent className="space-y-3 px-4 py-0">
                      {item.aiSummary && (
                        <p className="line-clamp-2 text-xs leading-relaxed text-muted-foreground">
                          {item.aiSummary}
                        </p>
                      )}
                      <div className="flex flex-wrap items-center justify-end gap-2">
                        <Button
                          type="button"
                          variant="outline"
                          size="xs"
                          onClick={() => onOpenMessage(item)}
                          className="h-7 gap-1 text-xs"
                        >
                          <MailOpenIcon className="size-3.5" aria-hidden="true" />
                          查看邮件
                        </Button>
                        {item.replyCapable && (
                          <Button
                            type="button"
                            size="xs"
                            onClick={() => onQuickReplyMessage(item)}
                            className="h-7 gap-1 text-xs"
                          >
                            <ReplyIcon className="size-3.5" aria-hidden="true" />
                            查看并回复
                          </Button>
                        )}
                      </div>
                    </CardContent>
                  </Card>
                );
              })}
            </div>
          )}
        </ScrollArea>
      </SheetContent>
    </Sheet>
  );
}
