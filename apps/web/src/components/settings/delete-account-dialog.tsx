import { useState } from "react";
import { Loader2Icon, Trash2Icon } from "lucide-react";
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
import { getProviderLabel } from "@/lib/format";
import { useDeleteAccount } from "@/services/queries/accounts";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { AccountSummary } from "@/services/transport";

export interface DeleteAccountDialogProps {
  target: AccountSummary | null;
  onClose: () => void;
  onDeleted?: (deletedId: string) => void;
}

export function DeleteAccountDialog({
  target,
  onClose,
  onDeleted,
}: DeleteAccountDialogProps) {
  const deleteMutation = useDeleteAccount();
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
      const result = await deleteMutation.mutateAsync({
        accountId: currentTarget.id,
      });
      onDeleted?.(currentTarget.id);
      onClose();

      if (result.deleted) {
        toast.add({
          type: "success",
          title: `已移除邮箱账号：${currentTarget.displayName}`,
          description: `已解除 ${currentTarget.email} 的本地同步绑定与缓存（云端服务器原始邮件不受影响）。`,
        });
      } else {
        toast.add({
          type: "info",
          title: "账号已不存在，列表已同步",
          description: `${currentTarget.email} 已不在本地账号列表中。`,
        });
      }
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(error, undefined, "移除邮箱账号失败，请稍后重试"),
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
          <DialogTitle className="flex items-center gap-2">
            <Trash2Icon className="size-4 text-destructive" aria-hidden="true" />
            确认删除邮箱账号
          </DialogTitle>
          <DialogDescription>
            {target ? (
              <>
                确定要从 Tuulik 移除账号{" "}
                <span className="font-medium text-foreground">
                  「{target.displayName}」
                </span>
                （{getProviderLabel(target.providerId)} ·{" "}
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.email}
                </code>
                ）吗？此操作会清除该账号的本地缓存与关联凭据引用，不会删除邮局服务器上的邮件。
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {deleteError && (
          <Alert variant="destructive">
            <AlertTitle>删除账号失败</AlertTitle>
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
            onClick={() => void handleConfirmDelete()}
            disabled={deleteMutation.isPending}
          >
            {deleteMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                正在删除...
              </>
            ) : (
              "确认删除账号"
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
