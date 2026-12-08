import { useState } from "react";
import { Loader2Icon } from "lucide-react";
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
  const { t } = useTranslation("dialogs");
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
          title: t("deleteCredential.toastDeletedTitle"),
          description: t("deleteCredential.toastDeletedDescription", {
            label: currentTarget.label,
            id: currentTarget.id,
          }),
        });
      } else {
        toast.add({
          type: "info",
          title: t("deleteCredential.toastNotFoundTitle"),
          description: t("deleteCredential.toastNotFoundDescription", {
            label: currentTarget.label,
            id: currentTarget.id,
          }),
        });
      }
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(
          error,
          undefined,
          t("deleteCredential.errorFallback"),
        ),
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
          <DialogTitle>{t("deleteCredential.title")}</DialogTitle>
          <DialogDescription>
            {target ? (
              <>
                {t("deleteCredential.descriptionPrefix")}{" "}
                <span className="font-medium text-foreground">「{target.label}」</span>
                {t("deleteCredential.descriptionMiddle")}
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.id}
                </code>
                {t("deleteCredential.descriptionSuffix")}
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {deleteError && (
          <DialogBody>
            <Alert variant="destructive">
              <AlertTitle>{t("deleteCredential.errorTitle")}</AlertTitle>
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
            onClick={handleConfirmDelete}
            disabled={deleteMutation.isPending}
          >
            {deleteMutation.isPending ? (
              <>
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
                {t("common.deleting")}
              </>
            ) : (
              t("common.confirmDelete")
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
