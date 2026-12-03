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
      <DialogContent className="max-h-[90svh] overflow-y-auto sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <MailPlusIcon className="size-4 text-muted-foreground" aria-hidden="true" />
            添加邮箱账号
          </DialogTitle>
          <DialogDescription>
            输入邮箱地址后自动识别国内外邮局参数（支持网易 RFC 2971、QQ、Gmail、Outlook 与自建邮局）。凭据仅透传给 Rust 后端加密保存。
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
