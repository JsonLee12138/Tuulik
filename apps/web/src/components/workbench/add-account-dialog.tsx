import { MailPlusIcon } from "lucide-react";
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
            添加邮箱账号
          </DialogTitle>
          <DialogDescription>
            选择主流邮局模板或直接输入邮箱地址，支持 OAuth2 浏览器授权、应用专用密码与客户端授权码，支持保存前实时测活。
          </DialogDescription>
        </DialogHeader>

        <AddAccountForm
          onClose={() => onOpenChange(false)}
          onAccountCreated={onAccountCreated}
        />
      </DialogContent>
    </Dialog>
  );
}
