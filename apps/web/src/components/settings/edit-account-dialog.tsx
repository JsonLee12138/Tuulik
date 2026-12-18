import { useState, type FormEvent } from "react";
import { PlugZapIcon } from "@animateicons/react/lucide";
import {
  AlertTriangleIcon,
  CheckCircle2Icon,
  Loader2Icon,
  Settings2Icon,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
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
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { toast } from "@/components/ui/toast";
import {
  useDetectMailProvider,
  useTestAccountConnection,
  useUpdateAccount,
} from "@/services/queries/accounts";
import type { AccountAuthMode, AccountSummary } from "@/services/transport";

export interface EditAccountDialogProps {
  account: AccountSummary | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

function EditAccountDialogForm({
  account,
  open,
  onOpenChange,
}: {
  account: AccountSummary;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useTranslation("settings");
  const { updateAccount, isPending: isSaving } = useUpdateAccount();
  const { testConnection, isPending: isTesting } = useTestAccountConnection();
  const detectQuery = useDetectMailProvider(
    account.email,
    open && Boolean(account.email),
    account.providerId,
  );

  const [displayName, setDisplayName] = useState(account.displayName);
  const [authMode, setAuthMode] = useState<AccountAuthMode>(
    account.authMode ?? "appPassword",
  );
  const [imapHostOverride, setImapHostOverride] = useState<string | null>(
    account.imapHost ?? null,
  );
  const [imapPortOverride, setImapPortOverride] = useState<string | null>(
    account.imapPort ? String(account.imapPort) : null,
  );
  const [smtpHostOverride, setSmtpHostOverride] = useState<string | null>(
    account.smtpHost ?? null,
  );
  const [smtpPortOverride, setSmtpPortOverride] = useState<string | null>(
    account.smtpPort ? String(account.smtpPort) : null,
  );
  const [secret, setSecret] = useState("");
  const [testNotice, setTestNotice] = useState<{
    type: "success" | "error";
    title: string;
    message: string;
  } | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  const imapHost = imapHostOverride ?? detectQuery.data?.imapHost ?? "";
  const imapPort =
    imapPortOverride ?? String(detectQuery.data?.imapPort ?? 993);
  const smtpHost = smtpHostOverride ?? detectQuery.data?.smtpHost ?? "";
  const smtpPort =
    smtpPortOverride ?? String(detectQuery.data?.smtpPort ?? 465);

  const parsePort = (raw: string, fallback: number): number => {
    const parsed = Number.parseInt(raw.trim(), 10);
    return Number.isFinite(parsed) && parsed > 0 && parsed <= 65535
      ? parsed
      : fallback;
  };

  const handleTest = async () => {
    setTestNotice(null);
    setSaveError(null);
    const trimmedSecret = secret.trim();
    if (!trimmedSecret) {
      setTestNotice({
        type: "error",
        title: t("accounts.editDialog.testFailedTitle"),
        message: t("accounts.editDialog.testRequiresSecret"),
      });
      return;
    }
    try {
      const res = await testConnection({
        email: account.email,
        providerId: account.providerId,
        authMode,
        imapHost: imapHost.trim() || undefined,
        imapPort: parsePort(imapPort, 993),
        smtpHost: smtpHost.trim() || undefined,
        smtpPort: parsePort(smtpPort, 465),
        secret: trimmedSecret,
      });
      setTestNotice({
        type: res.ok ? "success" : "error",
        title: res.ok
          ? t("accounts.editDialog.testSuccessTitle")
          : t("accounts.editDialog.testFailedTitle"),
        message: res.message,
      });
    } catch (error) {
      setTestNotice({
        type: "error",
        title: t("accounts.editDialog.testFailedTitle"),
        message: error instanceof Error ? error.message : String(error),
      });
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (isSaving) {
      return;
    }
    setSaveError(null);
    try {
      await updateAccount({
        accountId: account.id,
        displayName: displayName.trim() || account.displayName,
        authMode,
        imapHost: imapHost.trim() || undefined,
        imapPort: parsePort(imapPort, 993),
        smtpHost: smtpHost.trim() || undefined,
        smtpPort: parsePort(smtpPort, 465),
        ...(secret.trim() ? { secret: secret.trim() } : {}),
      });
      toast.add({
        type: "success",
        title: t("accounts.editDialog.toastSavedTitle"),
        description: t("accounts.editDialog.toastSavedDescription", {
          email: account.email,
        }),
      });
      onOpenChange(false);
    } catch (error) {
      setSaveError(error instanceof Error ? error.message : String(error));
    }
  };

  return (
    <form
      onSubmit={(e) => void handleSubmit(e)}
      className="flex min-h-0 flex-1 flex-col"
    >
      <DialogBody className="space-y-4">
        <div className="space-y-1.5">
          <label className="text-xs font-medium text-foreground">
            {t("accounts.editDialog.emailLabel")}
          </label>
          <Input
            value={account.email}
            readOnly
            disabled
            className="font-mono text-xs"
          />
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="edit-account-display-name"
            className="text-xs font-medium text-foreground"
          >
            {t("accounts.editDialog.displayNameLabel")}
          </label>
          <Input
            id="edit-account-display-name"
            value={displayName}
            onChange={(e) => setDisplayName(e.currentTarget.value)}
            placeholder={t("accounts.editDialog.displayNamePlaceholder")}
            disabled={isSaving}
          />
        </div>

        <div className="space-y-1.5">
          <label className="text-xs font-medium text-foreground">
            {t("accounts.editDialog.authModeLabel")}
          </label>
          <Select
            value={authMode}
            onValueChange={(value) => {
              if (value === "appPassword" || value === "oauth2Pkce") {
                setAuthMode(value);
              }
            }}
          >
            <SelectTrigger className="w-full">
              <SelectValue>
                {authMode === "oauth2Pkce"
                  ? t("accounts.editDialog.authModeOAuth")
                  : t("accounts.editDialog.authModeAppPassword")}
              </SelectValue>
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="appPassword">
                {t("accounts.editDialog.authModeAppPassword")}
              </SelectItem>
              <SelectItem value="oauth2Pkce">
                {t("accounts.editDialog.authModeOAuth")}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="space-y-1.5 sm:col-span-2">
            <label
              htmlFor="edit-account-imap-host"
              className="text-xs font-medium text-foreground"
            >
              {t("accounts.editDialog.imapHostLabel")}
            </label>
            <Input
              id="edit-account-imap-host"
              value={imapHost}
              onChange={(e) => setImapHostOverride(e.currentTarget.value)}
              disabled={isSaving}
            />
          </div>
          <div className="space-y-1.5">
            <label
              htmlFor="edit-account-imap-port"
              className="text-xs font-medium text-foreground"
            >
              {t("accounts.editDialog.imapPortLabel")}
            </label>
            <Input
              id="edit-account-imap-port"
              type="number"
              min={1}
              max={65535}
              value={imapPort}
              onChange={(e) => setImapPortOverride(e.currentTarget.value)}
              disabled={isSaving}
            />
          </div>
        </div>

        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div className="space-y-1.5 sm:col-span-2">
            <label
              htmlFor="edit-account-smtp-host"
              className="text-xs font-medium text-foreground"
            >
              {t("accounts.editDialog.smtpHostLabel")}
            </label>
            <Input
              id="edit-account-smtp-host"
              value={smtpHost}
              onChange={(e) => setSmtpHostOverride(e.currentTarget.value)}
              disabled={isSaving}
            />
          </div>
          <div className="space-y-1.5">
            <label
              htmlFor="edit-account-smtp-port"
              className="text-xs font-medium text-foreground"
            >
              {t("accounts.editDialog.smtpPortLabel")}
            </label>
            <Input
              id="edit-account-smtp-port"
              type="number"
              min={1}
              max={65535}
              value={smtpPort}
              onChange={(e) => setSmtpPortOverride(e.currentTarget.value)}
              disabled={isSaving}
            />
          </div>
        </div>

        <div className="space-y-1.5">
          <label
            htmlFor="edit-account-secret"
            className="text-xs font-medium text-foreground"
          >
            {t("accounts.editDialog.secretLabel")}
          </label>
          <Input
            id="edit-account-secret"
            type="password"
            value={secret}
            onChange={(e) => setSecret(e.currentTarget.value)}
            placeholder={t("accounts.editDialog.secretPlaceholder")}
            disabled={isSaving}
          />
        </div>

        {testNotice && (
          <Alert variant={testNotice.type === "error" ? "destructive" : "default"}>
            {testNotice.type === "error" ? (
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
            ) : (
              <CheckCircle2Icon className="size-4" aria-hidden="true" />
            )}
            <AlertTitle className="text-xs font-semibold">
              {testNotice.title}
            </AlertTitle>
            <AlertDescription className="text-xs">
              {testNotice.message}
            </AlertDescription>
          </Alert>
        )}

        {saveError && (
          <Alert variant="destructive">
            <AlertTriangleIcon className="size-4" aria-hidden="true" />
            <AlertTitle className="text-xs font-semibold">
              {t("accounts.editDialog.saveFailedTitle")}
            </AlertTitle>
            <AlertDescription className="text-xs">{saveError}</AlertDescription>
          </Alert>
        )}
      </DialogBody>

      <DialogFooter className="sm:justify-between">
        <AnimatedIconButton
          type="button"
          variant="outline"
          size="sm"
          disabled={isTesting || isSaving}
          onClick={() => void handleTest()}
          className="gap-1.5"
          renderIcon={(iconProps) =>
            isTesting ? (
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
            ) : (
              <PlugZapIcon size={14} className="size-3.5" {...iconProps} />
            )
          }
        >
          {isTesting
            ? t("accounts.editDialog.testingButton")
            : t("accounts.editDialog.testButton")}
        </AnimatedIconButton>

        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={isSaving}
            onClick={() => onOpenChange(false)}
          >
            {t("common.cancel")}
          </Button>
          <Button type="submit" size="sm" disabled={isSaving} className="gap-1.5">
            {isSaving && (
              <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
            )}
            {isSaving
              ? t("accounts.editDialog.savingButton")
              : t("accounts.editDialog.saveButton")}
          </Button>
        </div>
      </DialogFooter>
    </form>
  );
}

export function EditAccountDialog({
  account,
  open,
  onOpenChange,
}: EditAccountDialogProps) {
  const { t } = useTranslation("settings");
  if (!account) {
    return null;
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base font-semibold">
            <Settings2Icon className="size-4 text-primary" aria-hidden="true" />
            {t("accounts.editDialog.title")}
          </DialogTitle>
          <DialogDescription className="text-xs">
            {t("accounts.editDialog.description")}
          </DialogDescription>
        </DialogHeader>

        <EditAccountDialogForm
          key={`${account.id}-${open ? "open" : "closed"}`}
          account={account}
          open={open}
          onOpenChange={onOpenChange}
        />
      </DialogContent>
    </Dialog>
  );
}
