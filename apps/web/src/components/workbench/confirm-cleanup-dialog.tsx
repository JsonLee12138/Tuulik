import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { AlertTriangleIcon, Loader2Icon, Trash2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription } from "@/components/ui/alert";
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
  formatCleanupError,
  useExecuteCleanup,
  useResolveApprovalBatch,
} from "@/services/queries/cleanup";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import type {
  CleanupAction,
  CleanupExecutionResult,
  CleanupScope,
  PlanCleanupInput,
} from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export interface CleanupPlanRequest {
  scope: CleanupScope;
  accountId?: string | null;
  categoryId?: string | null;
  messageIds?: string[] | null;
  olderThanDays?: number | null;
  senderEmail?: string | null;
  unreadOnly?: boolean | null;
  readOnly?: boolean | null;
  action: CleanupAction;
  scopeLabel?: string;
}

export interface ConfirmCleanupDialogProps {
  open: boolean;
  sessionKey: number;
  request: CleanupPlanRequest | null;
  onOpenChange: (open: boolean) => void;
  onCleanupApplied?: (
    result: CleanupExecutionResult,
    appliedMessageIds: string[],
  ) => void;
}

export function ConfirmCleanupDialog({
  open,
  request,
  onOpenChange,
  onCleanupApplied,
}: ConfirmCleanupDialogProps) {
  const { t } = useTranslation("dialogs");
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const executeMutation = useExecuteCleanup();
  const resolveApprovalMutation = useResolveApprovalBatch();
  const [isConfirming, setIsConfirming] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const action = request?.action ?? "trash";
  const scopeLabel = request?.scopeLabel?.trim() || t("confirmCleanup.titleTrash");
  const title =
    action === "expunge"
      ? t("confirmCleanup.titleExpunge")
      : action === "archive"
        ? t("confirmCleanup.titleArchive")
        : t("confirmCleanup.titleTrash");

  const handleConfirm = async () => {
    if (!request || isConfirming) {
      return;
    }
    setIsConfirming(true);
    setErrorMessage(null);
    try {
      const planInput: PlanCleanupInput = {
        scope: request.scope,
        accountId: request.accountId ?? undefined,
        categoryId: request.categoryId ?? undefined,
        messageIds: request.messageIds ?? undefined,
        olderThanDays: request.olderThanDays ?? undefined,
        senderEmail: request.senderEmail ?? undefined,
        unreadOnly: request.unreadOnly ?? undefined,
        readOnly: request.readOnly ?? undefined,
        action: request.action,
      };
      const plan = await transport.planCleanup(planInput);
      if (plan.eligibleMessageIds.length === 0) {
        toast.add({
          type: "info",
          title: t("confirmCleanup.emptyTitle"),
          description: t("confirmCleanup.emptyDescription"),
        });
        onOpenChange(false);
        return;
      }

      const result = await executeMutation.mutateAsync({
        action: request.action,
        messageIds: plan.eligibleMessageIds,
        reason: request.scopeLabel ?? undefined,
        urgentInteractive: true,
      });

      let finalCount = result.affectedCount;
      if (
        result.status === "queuedForReview" &&
        result.queuedProposalId
      ) {
        const resolved = await resolveApprovalMutation.mutateAsync({
          decisions: [
            {
              proposalId: result.queuedProposalId,
              approved: true,
              reviewerNote: request.scopeLabel ?? "user confirmed cleanup",
            },
          ],
        });
        const firstRes = resolved.results[0];
        if (firstRes?.status === "failed") {
          throw new Error(
            firstRes.message || t("confirmCleanup.errorTitle"),
          );
        }
        finalCount = plan.eligibleMessageIds.length;
      }

      await Promise.all([
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
        queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      ]);

      onCleanupApplied?.(result, plan.eligibleMessageIds);
      toast.add({
        type: "success",
        title: t("confirmCleanup.toastSuccessTitle"),
        description: t("confirmCleanup.toastSuccessDescription", {
          count: finalCount,
        }),
      });
      onOpenChange(false);
    } catch (error) {
      setErrorMessage(
        formatCleanupError(error, t("confirmCleanup.errorTitle")),
      );
    } finally {
      setIsConfirming(false);
    }
  };

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      setErrorMessage(null);
    }
    onOpenChange(nextOpen);
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-sm font-semibold">
            <Trash2Icon
              className={
                action === "expunge"
                  ? "size-4 text-destructive"
                  : "size-4 text-muted-foreground"
              }
              aria-hidden="true"
            />
            {title}
          </DialogTitle>
          <DialogDescription className="text-xs">
            {t("confirmCleanup.descriptionScope", { scope: scopeLabel })}
          </DialogDescription>
        </DialogHeader>

        <DialogBody className="space-y-3 py-3">
          {action === "expunge" && (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertDescription className="text-xs">
                {t("confirmCleanup.permanentWarning")}
              </AlertDescription>
            </Alert>
          )}
          {errorMessage && (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertDescription className="text-xs">
                {errorMessage}
              </AlertDescription>
            </Alert>
          )}
        </DialogBody>

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={isConfirming}
            onClick={() => handleOpenChange(false)}
          >
            {t("common.cancel", { ns: "dialogs" })}
          </Button>
          <Button
            type="button"
            variant={action === "expunge" ? "destructive" : "default"}
            size="sm"
            disabled={isConfirming || !request}
            onClick={() => void handleConfirm()}
            className="gap-1.5"
          >
            {isConfirming && (
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
            )}
            {isConfirming
              ? t("confirmCleanup.executing")
              : t("confirmCleanup.confirmButton")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
