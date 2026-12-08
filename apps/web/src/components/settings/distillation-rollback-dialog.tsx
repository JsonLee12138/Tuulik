import { useRef, useState } from "react";
import { Loader2Icon, RotateCcwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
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
import { formatDateTimeLabel } from "@/lib/format";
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
  const { t } = useTranslation(["dialogs", "settings"]);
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
            ? t("distillationRollback.toastRolledBackProfile", {
                version: result.restoredProfileVersion,
              })
            : "";
        toast.add({
          type: "success",
          title: t("distillationRollback.toastRolledBackTitle"),
          description: t("distillationRollback.toastRolledBackDescription", {
            count: result.restoredRulesCount,
            profileNote,
          }),
        });
      } else {
        toast.add({
          type: "info",
          title: t("distillationRollback.toastUnavailableTitle"),
          description: t("distillationRollback.toastUnavailableDescription"),
        });
      }
    } catch (error) {
      setRollbackError(
        sanitizeCredentialError(
          error,
          undefined,
          t("distillationRollback.errorFallback"),
        ),
      );
    } finally {
      inFlightRef.current = false;
    }
  };

  const getTierLabel = (tier: string) => {
    switch (tier) {
      case "daily":
        return t("settings:analytics.tiers.daily");
      case "weekly":
        return t("settings:analytics.tiers.weekly");
      case "monthly":
        return t("settings:analytics.tiers.monthly");
      default:
        return tier;
    }
  };
  const tierLabel = target ? getTierLabel(target.tier) : null;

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
            <span>{t("distillationRollback.title")}</span>
          </DialogTitle>
          <DialogDescription>
            {target && tierLabel ? (
              <>
                {t("distillationRollback.descriptionPrefix")}{" "}
                <Badge variant="outline" className="mx-0.5 text-[10px]">
                  {tierLabel}
                </Badge>{" "}
                {t("distillationRollback.descriptionMiddle")}
                <code className="break-all rounded bg-muted px-1 py-0.5 font-mono text-xs text-foreground">
                  {target.id}
                </code>
                {t("distillationRollback.descriptionMiddle2", {
                  time: formatDateTimeLabel(target.createdAt),
                  created: target.rulesCreated,
                  disabled: target.rulesDisabled,
                })}
              </>
            ) : null}
          </DialogDescription>
        </DialogHeader>

        {rollbackError && (
          <DialogBody>
            <Alert variant="destructive">
              <AlertTitle>{t("distillationRollback.errorTitle")}</AlertTitle>
              <AlertDescription>{rollbackError}</AlertDescription>
            </Alert>
          </DialogBody>
        )}

        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => handleOpenChange(false)}
            disabled={rollbackMutation.isPending}
          >
            {t("common.cancel")}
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
                {t("distillationRollback.rollingBack")}
              </>
            ) : (
              t("distillationRollback.confirmButton")
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
