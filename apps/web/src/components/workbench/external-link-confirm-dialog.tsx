import { useCallback, useEffect, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { CopyIcon, ExternalLinkIcon } from "@animateicons/react/lucide";
import { Link2Icon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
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
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import {
  EVENT_EXTERNAL_LINK_REQUESTED,
  copyExternalLink,
  getExternalLinkActionPreference,
  openExternalLink,
  setExternalLinkActionPreference,
  subscribeExternalLinkRequested,
} from "@/lib/external-link-preference";
import { isTauriRuntime } from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

const DEDUPE_WINDOW_MS = 250;

interface ExternalLinkConfirmDialogProps {
  url: string | null;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

function ExternalLinkConfirmDialogBody({
  url,
  onClose,
}: {
  url: string;
  onClose: () => void;
}) {
  const { t } = useTranslation("dialogs");
  const transport = useTuulikTransport();
  const [rememberChoice, setRememberChoice] = useState(false);
  const [busyAction, setBusyAction] = useState<"copy" | "open" | null>(null);
  const copyIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: busyAction === null,
  });
  const openIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: busyAction === null,
  });

  const handleCopy = async () => {
    if (busyAction) {
      return;
    }
    setBusyAction("copy");
    try {
      await copyExternalLink(url, transport);
      if (rememberChoice) {
        setExternalLinkActionPreference("copy");
      }
      toast.add({
        type: "success",
        title: t("externalLink.toastCopiedTitle"),
        description: url,
      });
      onClose();
    } catch {
      toast.add({
        type: "error",
        title: t("externalLink.toastCopyFailedTitle"),
      });
    } finally {
      setBusyAction(null);
    }
  };

  const handleOpen = async () => {
    if (busyAction) {
      return;
    }
    setBusyAction("open");
    try {
      await openExternalLink(url, transport);
      if (rememberChoice) {
        setExternalLinkActionPreference("open");
      }
      onClose();
    } catch {
      toast.add({
        type: "error",
        title: t("externalLink.toastOpenFailedTitle"),
      });
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <>
      <DialogBody className="space-y-3.5">
        <div className="space-y-1.5">
          <p className="text-xs font-medium text-muted-foreground">
            {t("externalLink.targetLabel")}
          </p>
          <div className="max-h-32 overflow-y-auto rounded-lg border border-border bg-muted/40 px-3 py-2.5 font-mono text-xs leading-relaxed break-all text-foreground select-all">
            {url}
          </div>
        </div>

        <label className="flex cursor-pointer items-center gap-2 text-xs text-muted-foreground select-none">
          <Checkbox
            checked={rememberChoice}
            onCheckedChange={(checked) => setRememberChoice(Boolean(checked))}
          />
          <span>{t("externalLink.rememberChoice")}</span>
        </label>
      </DialogBody>

      <DialogFooter>
        <Button
          type="button"
          variant="outline"
          disabled={busyAction !== null}
          onClick={onClose}
        >
          {t("externalLink.cancelButton")}
        </Button>
        <Button
          type="button"
          variant="secondary"
          disabled={busyAction !== null}
          onClick={() => void handleCopy()}
          {...copyIcon.triggerProps}
        >
          <CopyIcon size={14} className="size-3.5" {...copyIcon.iconProps} />
          <span>{t("externalLink.copyButton")}</span>
        </Button>
        <Button
          type="button"
          disabled={busyAction !== null}
          onClick={() => void handleOpen()}
          {...openIcon.triggerProps}
        >
          <ExternalLinkIcon size={14} className="size-3.5" {...openIcon.iconProps} />
          <span>{t("externalLink.openButton")}</span>
        </Button>
      </DialogFooter>
    </>
  );
}

export function ExternalLinkConfirmDialog({
  url,
  open,
  onOpenChange,
}: ExternalLinkConfirmDialogProps) {
  const { t } = useTranslation("dialogs");

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 text-base">
            <Link2Icon className="size-4 text-primary" aria-hidden="true" />
            <span>{t("externalLink.title")}</span>
          </DialogTitle>
          <DialogDescription className="text-xs">
            {t("externalLink.description")}
          </DialogDescription>
        </DialogHeader>

        {url && (
          <ExternalLinkConfirmDialogBody
            key={`${url}-${open ? "open" : "closed"}`}
            url={url}
            onClose={() => onOpenChange(false)}
          />
        )}
      </DialogContent>
    </Dialog>
  );
}

export function GlobalExternalLinkDialogHost() {
  const { t } = useTranslation("dialogs");
  const transport = useTuulikTransport();
  const [pendingUrl, setPendingUrl] = useState<string | null>(null);
  const lastHandledRef = useRef<{ url: string; at: number } | null>(null);

  const handleIncomingUrl = useCallback(
    (rawUrl: string) => {
      const trimmed = rawUrl.trim();
      if (!trimmed) {
        return;
      }
      const now = Date.now();
      const prev = lastHandledRef.current;
      if (prev && prev.url === trimmed && now - prev.at < DEDUPE_WINDOW_MS) {
        return;
      }
      lastHandledRef.current = { url: trimmed, at: now };

      const pref = getExternalLinkActionPreference();
      if (pref === "open") {
        void openExternalLink(trimmed, transport).catch(() => {
          toast.add({
            type: "error",
            title: t("externalLink.toastOpenFailedTitle"),
          });
        });
        return;
      }
      if (pref === "copy") {
        void copyExternalLink(trimmed, transport)
          .then(() => {
            toast.add({
              type: "success",
              title: t("externalLink.toastCopiedTitle"),
              description: trimmed,
            });
          })
          .catch(() => {
            toast.add({
              type: "error",
              title: t("externalLink.toastCopyFailedTitle"),
            });
          });
        return;
      }
      setPendingUrl(trimmed);
    },
    [t, transport],
  );

  useEffect(() => {
    const unsubscribeInMemory =
      subscribeExternalLinkRequested(handleIncomingUrl);

    if (!isTauriRuntime()) {
      return unsubscribeInMemory;
    }

    let cancelled = false;
    let unlistenTauri: UnlistenFn | null = null;
    void listen<{ url?: string }>(EVENT_EXTERNAL_LINK_REQUESTED, (event) => {
      if (typeof event.payload?.url === "string") {
        handleIncomingUrl(event.payload.url);
      }
    })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlistenTauri = fn;
        }
      })
      .catch(() => {
        // Ignore unavailable Tauri event bridge.
      });

    return () => {
      cancelled = true;
      unlistenTauri?.();
      unsubscribeInMemory();
    };
  }, [handleIncomingUrl]);

  return (
    <ExternalLinkConfirmDialog
      url={pendingUrl}
      open={Boolean(pendingUrl)}
      onOpenChange={(open) => {
        if (!open) {
          setPendingUrl(null);
        }
      }}
    />
  );
}
