import {
  ClockIcon,
  RefreshCwIcon,
  ShieldAlertIcon,
  ShieldCheckIcon,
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
import {
  formatApprovalWindow,
  formatScheduleLabel,
  getApprovalKindLabel,
  getApprovalSourceLabel,
  isDestructiveApprovalKind,
} from "@/lib/format";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { ApprovalProposalSummary } from "@/services/transport";

export interface ApprovalsSheetProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  proposals: ApprovalProposalSummary[] | undefined;
  isLoading: boolean;
  error: unknown;
  onRetry: () => void;
}

export function ApprovalsSheet({
  open,
  onOpenChange,
  proposals,
  isLoading,
  error,
  onRetry,
}: ApprovalsSheetProps) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent side="right" className="flex w-full flex-col gap-0 p-0 sm:max-w-xl">
        <SheetHeader className="border-b border-border px-5 py-4">
          <div className="flex items-center gap-2">
            <ShieldAlertIcon className="size-4.5 text-amber-600 dark:text-amber-400" aria-hidden="true" />
            <SheetTitle>待审批提案队列</SheetTitle>
          </div>
          <SheetDescription>
            高危不可逆操作与高影响规则提案按 ADR-002 落入合并审阅队列，不在日常工作流中频繁弹窗打扰。
          </SheetDescription>
        </SheetHeader>

        <div className="border-b border-border bg-muted/35 px-5 py-2.5 text-xs text-muted-foreground">
          永久删除（Expunge）等 L3 操作放行时须叠加逐条勾选确认与 OS 原生生物/密码验证；无桌面会话一律 Fail-Closed。
        </div>

        <ScrollArea className="min-h-0 flex-1">
          <div className="space-y-3 p-5">
            {isLoading ? (
              <div className="space-y-3" role="status" aria-label="提案队列加载中">
                <Skeleton className="h-28 w-full rounded-xl" />
                <Skeleton className="h-28 w-full rounded-xl" />
              </div>
            ) : error ? (
              <Alert variant="destructive">
                <AlertTitle>待审批队列加载失败</AlertTitle>
                <AlertDescription className="mt-1 space-y-2">
                  <p>
                    {sanitizeCredentialError(
                      error,
                      undefined,
                      "无法读取待审批提案队列，请检查守护进程连接。",
                    )}
                  </p>
                  <Button type="button" variant="outline" size="sm" onClick={onRetry}>
                    <RefreshCwIcon className="size-3.5" aria-hidden="true" />
                    重新获取
                  </Button>
                </AlertDescription>
              </Alert>
            ) : !proposals || proposals.length === 0 ? (
              <Empty className="border border-dashed border-border py-12">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <ShieldCheckIcon className="size-5" aria-hidden="true" />
                  </EmptyMedia>
                  <EmptyTitle className="text-sm">当前没有待审阅提案</EmptyTitle>
                  <EmptyDescription className="text-xs">
                    当 MCP Agent 发起清理请求或周期规则蒸馏产生高影响建议时，会汇总在此处等待你统一放行。
                  </EmptyDescription>
                </EmptyHeader>
              </Empty>
            ) : (
              proposals.map((proposal) => (
                <Card key={proposal.id} className="gap-3 py-4 shadow-none">
                  <CardHeader className="gap-2 px-4 py-0">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <Badge
                        variant={
                          isDestructiveApprovalKind(proposal.kind)
                            ? "destructive"
                            : "secondary"
                        }
                        className="rounded-sm text-[11px]"
                      >
                        {getApprovalKindLabel(proposal.kind)}
                      </Badge>
                      <span className="text-xs font-medium tabular-nums text-foreground">
                        影响 {proposal.affectedCount} 项
                      </span>
                    </div>
                    <CardTitle className="text-sm font-medium leading-snug">
                      {proposal.title}
                    </CardTitle>
                  </CardHeader>

                  <CardContent className="space-y-2.5 px-4 py-0 text-xs text-muted-foreground">
                    <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
                      <div>
                        <span className="text-foreground/70">提案来源：</span>
                        <code className="rounded bg-muted px-1.5 py-0.5 font-mono text-[11px] text-foreground">
                          {getApprovalSourceLabel(proposal.source)}
                        </code>
                      </div>
                      <div className="flex items-center gap-1">
                        <ClockIcon className="size-3 shrink-0" aria-hidden="true" />
                        <span>计划窗：{formatApprovalWindow(proposal.scheduledWindow)}</span>
                      </div>
                    </div>

                    <div className="flex items-center justify-between border-t border-border/70 pt-2.5">
                      <span className="tabular-nums text-[11px]">
                        创建于 {formatScheduleLabel(proposal.createdAt)}
                      </span>
                      <span className="text-[11px] text-muted-foreground">
                        审阅放行接口于 Phase 4 接通
                      </span>
                    </div>
                  </CardContent>
                </Card>
              ))
            )}
          </div>
        </ScrollArea>
      </SheetContent>
    </Sheet>
  );
}
