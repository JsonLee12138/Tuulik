import { useRef, useState } from "react";
import { Loader2Icon, RotateCcwIcon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { toast } from "@/components/ui/toast";
import { formatDateTimeLabel, getDistillationTierMeta } from "@/lib/format";
import { useRollbackDistillationRun } from "@/services/queries/analytics";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type {
  DistillationRunSummary,
  RollbackDistillationRunResult,
} from "@/services/transport";

export interface DistillationRollbackDialogProps {
  target: DistillationRunSummary | null;
  onClose: () => void;
  onRolledBack: (
    run: DistillationRunSummary,
    result: RollbackDistillationRunResult,
  ) => void;
}

export function DistillationRollbackDialog({
  target,
  onClose,
  onRolledBack,
}: DistillationRollbackDialogProps) {
  const rollbackMutation = useRollbackDistillationRun();
  const inFlightRef = useRef(false);
  const [rollbackError, setRollbackError] = useState<string | null>(null);
  const [prevTargetId, setPrevTargetId] = useState<string | null>(
    target?.id ?? null,
  );

  const currentTargetId = target?.id ?? null;
  if (currentTargetId !== prevTargetId) {
    setPrevTargetId(currentTargetId);
    setRollbackError(null);
  }

  const handleOpenChange = (open: boolean) => {
    if (!open && !rollbackMutation.isPending) {
      setRollbackError(null);
      onClose();
    }
  };

  const handleConfirmRollback = async () => {
    if (!target || rollbackMutation.isPending || inFlightRef.current) {
      return;
    }

    inFlightRef.current = true;
    const currentTarget = target;
    setRollbackError(null);

    try {
      const result = await rollbackMutation.mutateAsync({
        runId: currentTarget.id,
      });
      onRolledBack(currentTarget, result);
      onClose();

      if (result.rolledBack) {
        const profileNote =
          result.restoredProfileVersion !== null
            ? `，用户偏好画像恢复至 v${result.restoredProfileVersion}`
            : "";
        toast.add({
          type: "success",
          title: "已回滚蒸馏批次",
          description: `已恢复 ${result.restoredRulesCount} 条规则状态${profileNote}。`,
        });
      } else {
        toast.add({
          type: "info",
          title: "该批次暂不可回滚",
          description: "可能已在其他会话回滚，列表已刷新。",
        });
      }
    } catch (error) {
      setRollbackError(
        sanitizeCredentialError(
          error,
          undefined,
          "回滚规则蒸馏批次失败，请稍后重试",
        ),
      );
    } finally {
      inFlightRef.current = false;
    }
  };

  const tierMeta = target ? getDistillationTierMeta(target.tier) : null;

  return (
    <Dialog open={target !== null} onOpenChange={handleOpenChange}>
      <DialogContent
        role="alertdialog"
        showCloseButton={!rollbackMutation.isPending}
        className="sm:max-w-md"
      >
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <RotateCcwIcon
              className="size-4 text-amber-600 dark:text-amber-400"
              aria-hidden="true"
            />
            <span>确认回滚规则蒸馏批次</span>
          </DialogTitle>
          <DialogDescription>
            {target && tierMeta ? (
              <>
                确定要回滚该{" "}
                <Badge variant="outline" className="mx-0.5 text-[10px]">
                  {tierMeta.label}
                </Badge>{" "}
                批次（
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.id}
                </code>
                ，执行于 {formatDateTimeLabel(target.createdAt)}）吗？系统将恢复该批次变更的
                L0 规则（涉及新增 {target.rulesCreated} 条 / 停用{" "}
                {target.rulesDisabled} 条）及对应的月度用户偏好画像版本。
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {rollbackError && (
          <Alert variant="destructive">
            <AlertTitle>回滚失败</AlertTitle>
            <AlertDescription>{rollbackError}</AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => handleOpenChange(false)}
            disabled={rollbackMutation.isPending}
          >
            取消
          </Button>
          <Button
            type="button"
            variant="destructive"
            size="sm"
            onClick={() => void handleConfirmRollback()}
            disabled={rollbackMutation.isPending}
          >
            {rollbackMutation.isPending ? (
              <>
                <Loader2Icon
                  className="size-3.5 animate-spin"
                  aria-hidden="true"
                />
                正在回滚...
              </>
            ) : (
              "确认回滚"
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
