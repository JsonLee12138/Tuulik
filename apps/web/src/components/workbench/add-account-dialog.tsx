import { MailPlusIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import type { AccountSummary } from "@/services/transport";
import { AddAccountForm } from "./add-account-form";

export interface AddAccountDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onAccountCreated?: (account: AccountSummary) => void;
}

export function AddAccountDialog({
  open,
  onOpenChange,
  onAccountCreated,
}: AddAccountDialogProps) {
  const { t } = useTranslation("dialogs");
  // Unmount synchronously when closed so AnimatePresence never retains a password input in the DOM during exit transitions.
  if (!open) {
    return null;
  }

  return (
    <Dialog open onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[90svh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <MailPlusIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            {t("addAccount.title")}
          </DialogTitle>
          <DialogDescription>{t("addAccount.description")}</DialogDescription>
        </DialogHeader>

        <AddAccountForm
          onClose={() => onOpenChange(false)}
          onAccountCreated={onAccountCreated}
        />
      </DialogContent>
    </Dialog>
  );
}
