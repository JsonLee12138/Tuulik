import { useState } from "react";
import { Loader2Icon, Trash2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogBody,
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
  const { t } = useTranslation("dialogs");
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
          title: t("deleteAccount.toastDeletedTitle", {
            name: currentTarget.displayName,
          }),
          description: t("deleteAccount.toastDeletedDescription", {
            email: currentTarget.email,
          }),
        });
      } else {
        toast.add({
          type: "info",
          title: t("deleteAccount.toastNotFoundTitle"),
          description: t("deleteAccount.toastNotFoundDescription", {
            email: currentTarget.email,
          }),
        });
      }
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(error, undefined, t("deleteAccount.errorFallback")),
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
            {t("deleteAccount.title")}
          </DialogTitle>
          <DialogDescription>
            {target ? (
              <>
                {t("deleteAccount.descriptionPrefix")}{" "}
                <span className="font-medium text-foreground">
                  「{target.displayName}」
                </span>
                {t("deleteAccount.descriptionMiddle", {
                  provider: getProviderLabel(target.providerId),
                })}
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.email}
                </code>
                {t("deleteAccount.descriptionSuffix")}
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {deleteError && (
          <DialogBody>
            <Alert variant="destructive">
              <AlertTitle>{t("deleteAccount.errorTitle")}</AlertTitle>
              <AlertDescription>{deleteError}</AlertDescription>
            </Alert>
          </DialogBody>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => handleOpenChange(false)}
            disabled={deleteMutation.isPending}
          >
            {t("common.cancel")}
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
                {t("common.deleting")}
              </>
            ) : (
              t("deleteAccount.confirmButton")
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
