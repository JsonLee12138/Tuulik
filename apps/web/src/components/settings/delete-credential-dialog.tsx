import { useState } from "react";
import { Loader2Icon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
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
import {
  sanitizeCredentialError,
  useDeleteCredential,
} from "@/services/queries/credentials";
import type { CredentialSummary } from "@/services/transport";

export interface DeleteCredentialDialogProps {
  target: CredentialSummary | null;
  onClose: () => void;
  onDeleted: (deletedId: string) => void;
}

export function DeleteCredentialDialog({
  target,
  onClose,
  onDeleted,
}: DeleteCredentialDialogProps) {
  const deleteMutation = useDeleteCredential();
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [prevTargetId, setPrevTargetId] = useState<string | null>(target?.id ?? null);

  const currentTargetId = target?.id ?? null;
  if (currentTargetId !== prevTargetId) {
    setPrevTargetId(currentTargetId);
    setDeleteError(null);
  }

  const handleOpenChange = (open: boolean) => {
    if (!open && !deleteMutation.isPending) {
      setDeleteError(null);
      onClose();
    }
  };

  const handleConfirmDelete = async () => {
    if (!target || deleteMutation.isPending) {
      return;
    }

    const currentTarget = target;
    setDeleteError(null);

    try {
      const result = await deleteMutation.mutateAsync({ id: currentTarget.id });
      onDeleted(currentTarget.id);
      onClose();

      if (result.deleted) {
        toast.add({
          type: "success",
          title: "凭据已删除",
          description: `已从本地加密库移除「${currentTarget.label}」（${currentTarget.id}）。`,
        });
      } else {
        toast.add({
          type: "info",
          title: "凭据已不存在，列表已同步",
          description: `「${currentTarget.label}」（${currentTarget.id}）已不在本地加密库中。`,
        });
      }
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(error, undefined, "删除凭据失败，请稍后重试"),
      );
    }
  };

  return (
    <Dialog open={target !== null} onOpenChange={handleOpenChange}>
      <DialogContent
        role="alertdialog"
        showCloseButton={!deleteMutation.isPending}
        className="sm:max-w-md"
      >
        <DialogHeader>
          <DialogTitle>确认删除凭据</DialogTitle>
          <DialogDescription>
            {target ? (
              <>
                确定要从本地加密库删除凭据{" "}
                <span className="font-medium text-foreground">「{target.label}」</span>
                （
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.id}
                </code>
                ）吗？删除后，依赖此凭据的邮箱同步或 AI 通道将需要重新配置。
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {deleteError && (
          <Alert variant="destructive">
            <AlertTitle>删除失败</AlertTitle>
            <AlertDescription>{deleteError}</AlertDescription>
          </Alert>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => handleOpenChange(false)}
            disabled={deleteMutation.isPending}
          >
            取消
          </Button>
          <Button
            type="button"
            variant="destructive"
            size="sm"
            onClick={handleConfirmDelete}
            disabled={deleteMutation.isPending}
          >
            {deleteMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                正在删除...
              </>
            ) : (
              "确认删除"
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
