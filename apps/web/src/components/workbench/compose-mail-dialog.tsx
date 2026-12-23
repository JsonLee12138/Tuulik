import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type KeyboardEvent,
} from "react";
import {
  FileTextIcon,
  PaperclipIcon,
  SaveIcon,
  SendIcon,
  Trash2Icon,
  XIcon,
} from "@animateicons/react/lucide";
import { AlertTriangleIcon, Loader2Icon, PenSquareIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { AnimatedIconButton } from "@/components/settings/animated-icon-button";
import { Alert, AlertDescription } from "@/components/ui/alert";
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
import { Input } from "@/components/ui/input";
import { createImeCompositionHandlers } from "@/lib/ime";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { toast } from "@/components/ui/toast";
import { useAnimatedIcon } from "@/hooks/use-animated-icon";
import { formatBytes, formatRelativeTime, getProviderLabel } from "@/lib/format";
import { isString } from "@/lib/utils";
import {
  useComposeDrafts,
  useDeleteComposeDraft,
  useSaveComposeDraft,
  useSendMail,
} from "@/services/queries/messages";
import type { AccountSummary, ComposeAttachment, ComposeDraft } from "@/services/transport";
import {
  LexicalEmailEditor,
  type LexicalEmailContent,
  type LexicalEmailEditorHandle,
} from "./lexical-email-editor";

const MAX_COMPOSE_ATTACHMENT_BYTES = 25 * 1024 * 1024;
const EMAIL_PATTERN = /^[^\s<>@,;]+@[^\s<>@,;\s]+\.[^\s<>@,;\s]+$/;

export interface ComposeMailPrefill {
  to?: string[];
  subject?: string;
  bodyText?: string;
}

export interface ComposeMailDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  accounts: AccountSummary[];
  defaultAccountId?: string | null;
  initialPrefill?: ComposeMailPrefill | null;
}

function escapeHtmlText(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function plainTextToParagraphHtml(text: string): string {
  const normalized = text.replace(/\r\n/g, "\n").trim();

  if (!normalized) {
    return "";
  }

  return normalized
    .split(/\n{2,}/)
    .map((block) => `<p>${escapeHtmlText(block).replace(/\n/g, "<br/>")}</p>`)
    .join("");
}

function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const raw = isString(reader.result) ? reader.result : "";
      const idx = raw.indexOf(",");
      resolve(idx >= 0 ? raw.slice(idx + 1) : raw);
    };

    reader.onerror = () => reject(reader.error ?? new Error("Failed to read file"));
    reader.readAsDataURL(file);
  });
}

function mergeRecipientTokens(values: string[], rawText: string): string[] {
  const tokens = rawText
    .split(/[\s,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);

  if (tokens.length === 0) {
    return values;
  }

  const next = [...values];

  for (const token of tokens) {
    if (!next.some((item) => item.toLowerCase() === token.toLowerCase())) {
      next.push(token);
    }
  }

  return next;
}

function ChipRemoveButton({
  disabled,
  ariaLabel,
  onClick,
}: {
  disabled?: boolean;
  ariaLabel: string;
  onClick: () => void;
}) {
  const anim = useAnimatedIcon({
    initial: false,
    hover: true,
    enabled: !disabled,
  });

  return (
    <button
      type="button"
      disabled={disabled}
      aria-label={ariaLabel}
      onClick={onClick}
      className="rounded-sm text-muted-foreground hover:text-foreground"
      {...anim.triggerProps}
    >
      <XIcon size={12} className="size-3" {...anim.iconProps} />
    </button>
  );
}

function RecipientChipField({
  id,
  label,
  placeholder,
  values,
  draft,
  onChange,
  onDraftChange,
  disabled,
}: {
  id: string;
  label: string;
  placeholder: string;
  values: string[];
  draft: string;
  onChange: (next: string[]) => void;
  onDraftChange: (next: string) => void;
  disabled?: boolean;
}) {
  const commitDraft = useCallback(
    (rawText: string) => {
      const next = mergeRecipientTokens(values, rawText);

      if (next !== values) {
        onChange(next);
      }

      if (rawText.trim()) {
        onDraftChange("");
      }
    },
    [onChange, onDraftChange, values],
  );

  const isComposingRef = useRef(false);

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter" || event.key === "," || event.key === ";" || event.key === "Tab") {
      if (draft.trim()) {
        event.preventDefault();
        commitDraft(draft);
      }
    } else if (event.key === "Backspace" && !draft && values.length > 0) {
      onChange(values.slice(0, -1));
    }
  };

  const imeHandlers = createImeCompositionHandlers<HTMLInputElement>({
    isComposingRef,
    onKeyDown: handleKeyDown,
  });

  return (
    <div className="space-y-1">
      <div className="flex flex-wrap items-center gap-1.5 rounded-lg border border-input bg-background px-2.5 py-1.5 focus-within:border-ring focus-within:ring-2 focus-within:ring-ring/30">
        <label htmlFor={id} className="shrink-0 text-xs font-medium text-muted-foreground">
          {label}
        </label>
        {values.map((addr) => (
          <Badge
            key={addr}
            variant="secondary"
            className="h-6 gap-1 rounded-md px-2 text-xs font-normal"
          >
            <span>{addr}</span>
            <ChipRemoveButton
              disabled={disabled}
              ariaLabel={`Remove ${addr}`}
              onClick={() => onChange(values.filter((item) => item !== addr))}
            />
          </Badge>
        ))}
        <input
          id={id}
          type="text"
          value={draft}
          disabled={disabled}
          onChange={(e) => onDraftChange(e.currentTarget.value)}
          onCompositionStart={imeHandlers.onCompositionStart}
          onCompositionEnd={imeHandlers.onCompositionEnd}
          onKeyDown={imeHandlers.onKeyDown}
          placeholder={values.length === 0 ? placeholder : ""}
          className="min-w-40 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground"
        />
      </div>
    </div>
  );
}

export function ComposeMailDialog({
  open,
  onOpenChange,
  accounts,
  defaultAccountId,
  initialPrefill = null,
}: ComposeMailDialogProps) {
  const { t } = useTranslation("composer");
  const draftsQuery = useComposeDrafts(open);
  const saveDraftMutation = useSaveComposeDraft();
  const deleteDraftMutation = useDeleteComposeDraft();
  const sendMailMutation = useSendMail();

  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const editorRef = useRef<LexicalEmailEditorHandle | null>(null);
  const bodySnapshotRef = useRef<LexicalEmailContent>({ html: "", text: "" });
  const [accountId, setAccountId] = useState("");
  const [draftId, setDraftId] = useState<string | null>(null);
  const [toList, setToList] = useState<string[]>([]);
  const [ccList, setCcList] = useState<string[]>([]);
  const [bccList, setBccList] = useState<string[]>([]);
  const [toDraft, setToDraft] = useState("");
  const [ccDraft, setCcDraft] = useState("");
  const [bccDraft, setBccDraft] = useState("");
  const [showCc, setShowCc] = useState(false);
  const [showBcc, setShowBcc] = useState(false);
  const [subject, setSubject] = useState("");
  const [hasBodyText, setHasBodyText] = useState(false);
  const [initialHtml, setInitialHtml] = useState("");
  const [editorSessionKey, setEditorSessionKey] = useState(1);
  const [attachments, setAttachments] = useState<ComposeAttachment[]>([]);
  const [showDraftsPanel, setShowDraftsPanel] = useState(false);
  const [isDraggingFiles, setIsDraggingFiles] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const [lastSavedHint, setLastSavedHint] = useState(false);
  const appliedPrefillRef = useRef<ComposeMailPrefill | null>(null);

  useEffect(() => {
    if (!open) {
      appliedPrefillRef.current = null;

      return;
    }

    if (!initialPrefill || appliedPrefillRef.current === initialPrefill) {
      return;
    }

    appliedPrefillRef.current = initialPrefill;
    const nextTo = (initialPrefill.to ?? []).map((item) => item.trim()).filter(Boolean);
    const nextSubject = initialPrefill.subject ?? "";
    const nextBodyText = initialPrefill.bodyText ?? "";
    const nextHtml = plainTextToParagraphHtml(nextBodyText);

    setDraftId(null);
    setToList(nextTo);
    setSubject(nextSubject);
    setInitialHtml(nextHtml);
    bodySnapshotRef.current = { html: nextHtml, text: nextBodyText };
    setHasBodyText(nextBodyText.trim().length > 0);
    setEditorSessionKey((k) => k + 1);
    setDirty(nextTo.length > 0 || nextSubject.trim().length > 0 || nextBodyText.trim().length > 0);
    setFormError(null);
  }, [initialPrefill, open]);

  const preferredAccountId = useMemo(() => {
    if (defaultAccountId && accounts.some((a) => a.id === defaultAccountId)) {
      return defaultAccountId;
    }

    return accounts[0]?.id ?? "";
  }, [accounts, defaultAccountId]);

  const effectiveAccountId =
    accountId && accounts.some((a) => a.id === accountId) ? accountId : preferredAccountId;

  const selectedAccount = accounts.find((acc) => acc.id === effectiveAccountId) ?? null;

  const duplicateEmails = useMemo(() => {
    const counts = new Map<string, number>();

    for (const acc of accounts) {
      const key = acc.email.trim().toLowerCase();
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }

    const duplicates = new Set<string>();

    for (const [emailKey, count] of counts) {
      if (count > 1) {
        duplicates.add(emailKey);
      }
    }

    return duplicates;
  }, [accounts]);

  const formatSenderOptionLabel = useCallback(
    (acc: AccountSummary) => {
      const base = `${acc.displayName} <${acc.email}>`;

      if (duplicateEmails.has(acc.email.trim().toLowerCase())) {
        return `${base} · ${getProviderLabel(acc.providerId)}`;
      }

      return base;
    },
    [duplicateEmails],
  );

  const resetComposeForm = useCallback(() => {
    setDraftId(null);
    setAccountId(preferredAccountId);
    setToList([]);
    setCcList([]);
    setBccList([]);
    setToDraft("");
    setCcDraft("");
    setBccDraft("");
    setShowCc(false);
    setShowBcc(false);
    setSubject("");
    bodySnapshotRef.current = { html: "", text: "" };
    setHasBodyText(false);
    setInitialHtml("");
    setEditorSessionKey((k) => k + 1);
    setAttachments([]);
    setShowDraftsPanel(false);
    setFormError(null);
    setDirty(false);
    setLastSavedHint(false);
  }, [preferredAccountId]);

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen) {
      resetComposeForm();
    }

    onOpenChange(nextOpen);
  };

  const hasContent = useMemo(
    () =>
      toList.length > 0 ||
      ccList.length > 0 ||
      bccList.length > 0 ||
      toDraft.trim().length > 0 ||
      ccDraft.trim().length > 0 ||
      bccDraft.trim().length > 0 ||
      subject.trim().length > 0 ||
      hasBodyText ||
      attachments.length > 0,
    [
      attachments.length,
      bccDraft,
      bccList.length,
      ccDraft,
      ccList.length,
      hasBodyText,
      subject,
      toDraft,
      toList.length,
    ],
  );

  const persistDraft = useCallback(async () => {
    if (!effectiveAccountId || !hasContent) {
      return;
    }

    const finalTo = mergeRecipientTokens(toList, toDraft);
    const finalCc = mergeRecipientTokens(ccList, ccDraft);
    const finalBcc = mergeRecipientTokens(bccList, bccDraft);
    const latestBody = editorRef.current?.getContent() ?? bodySnapshotRef.current;
    bodySnapshotRef.current = latestBody;

    try {
      const saved = await saveDraftMutation.mutateAsync({
        id: draftId,
        accountId: effectiveAccountId,
        to: finalTo,
        cc: finalCc,
        bcc: finalBcc,
        subject,
        bodyHtml: latestBody.html.trim(),
        bodyText: latestBody.text,
        attachments,
      });

      setDraftId(saved.id);
      setToList(finalTo);
      setCcList(finalCc);
      setBccList(finalBcc);
      setToDraft("");
      setCcDraft("");
      setBccDraft("");
      setDirty(false);
      setLastSavedHint(true);
      toast.add({
        type: "success",
        title: t("modal.draftSaved"),
      });
    } catch (error) {
      toast.add({
        type: "error",
        title: t("modal.draftSavedError"),
        description: error instanceof Error ? error.message : undefined,
      });
    }
  }, [
    attachments,
    bccDraft,
    bccList,
    ccDraft,
    ccList,
    draftId,
    effectiveAccountId,
    hasContent,
    saveDraftMutation,
    subject,
    t,
    toDraft,
    toList,
  ]);

  const appendFiles = useCallback(
    async (fileList: FileList | null) => {
      if (!fileList || fileList.length === 0) {
        return;
      }

      setFormError(null);
      let runningTotal = attachments.reduce((sum, a) => sum + a.sizeBytes, 0);
      const added: ComposeAttachment[] = [];

      for (const file of Array.from(fileList)) {
        if (runningTotal + file.size > MAX_COMPOSE_ATTACHMENT_BYTES) {
          setFormError(t("modal.attachmentLimitError"));
          break;
        }

        try {
          const dataBase64 = await readFileAsBase64(file);
          runningTotal += file.size;
          added.push({
            id: `att-local-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
            filename: file.name || "attachment.bin",
            mimeType: file.type || "application/octet-stream",
            sizeBytes: file.size,
            dataBase64,
          });
        } catch {
          setFormError(t("modal.attachmentReadError"));
        }
      }

      if (added.length > 0) {
        setAttachments((prev) => [...prev, ...added]);
        setDirty(true);
      }
    },
    [attachments, t],
  );

  const handleRestoreDraft = (draft: ComposeDraft) => {
    setDraftId(draft.id);
    setAccountId(draft.accountId || preferredAccountId);
    setToList(draft.to);
    setCcList(draft.cc);
    setBccList(draft.bcc);
    setToDraft("");
    setCcDraft("");
    setBccDraft("");
    setShowCc(draft.cc.length > 0);
    setShowBcc(draft.bcc.length > 0);
    setSubject(draft.subject);
    bodySnapshotRef.current = { html: draft.bodyHtml, text: draft.bodyText };
    setHasBodyText(draft.bodyText.trim().length > 0);
    setInitialHtml(draft.bodyHtml);
    setEditorSessionKey((k) => k + 1);
    setAttachments(draft.attachments);
    setShowDraftsPanel(false);
    setDirty(false);
    setFormError(null);
  };

  const handleDeleteDraft = async (targetId: string) => {
    await deleteDraftMutation.mutateAsync({ draftId: targetId });

    if (draftId === targetId) {
      setDraftId(null);
    }
  };

  const handleSend = useCallback(async () => {
    if (sendMailMutation.isPending) {
      return;
    }

    setFormError(null);

    if (!effectiveAccountId) {
      toast.add({
        type: "error",
        title: t("modal.noAccount"),
      });

      return;
    }

    const finalTo = mergeRecipientTokens(toList, toDraft);
    const finalCc = mergeRecipientTokens(ccList, ccDraft);
    const finalBcc = mergeRecipientTokens(bccList, bccDraft);
    const allRecipients = [...finalTo, ...finalCc, ...finalBcc];

    if (allRecipients.length === 0) {
      toast.add({
        type: "error",
        title: t("modal.missingRecipientError"),
      });

      return;
    }

    const invalidRecipient = allRecipients.find((addr) => !EMAIL_PATTERN.test(addr));

    if (invalidRecipient) {
      toast.add({
        type: "error",
        title: t("modal.invalidEmailError", { email: invalidRecipient }),
      });

      return;
    }

    setToList(finalTo);
    setCcList(finalCc);
    setBccList(finalBcc);
    setToDraft("");
    setCcDraft("");
    setBccDraft("");

    const latestBody = editorRef.current?.getContent() ?? bodySnapshotRef.current;
    bodySnapshotRef.current = latestBody;

    if (!latestBody.text.trim() && attachments.length === 0) {
      toast.add({
        type: "error",
        title: t("modal.emptyBodyError"),
      });

      return;
    }

    try {
      await sendMailMutation.mutateAsync({
        accountId: effectiveAccountId,
        to: finalTo,
        cc: finalCc,
        bcc: finalBcc,
        subject: subject.trim(),
        bodyHtml: latestBody.html.trim(),
        bodyText: latestBody.text.trim(),
        attachments,
        draftId,
      });
      toast.add({
        type: "success",
        title: t("modal.sentTitle"),
        description: t("modal.sentDescription", { count: allRecipients.length }),
      });
      resetComposeForm();
      onOpenChange(false);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setFormError(message);
      toast.add({
        type: "error",
        title: message,
      });
    }
  }, [
    attachments,
    bccDraft,
    bccList,
    ccDraft,
    ccList,
    draftId,
    effectiveAccountId,
    onOpenChange,
    resetComposeForm,
    sendMailMutation,
    subject,
    t,
    toDraft,
    toList,
  ]);

  const handleSendRef = useRef(handleSend);
  useEffect(() => {
    handleSendRef.current = handleSend;
  }, [handleSend]);

  const handleSubmitShortcut = useCallback(() => {
    void handleSendRef.current();
  }, []);

  const handleEditorDirtyChange = useCallback((hasText: boolean) => {
    setHasBodyText(hasText);

    if (hasText) {
      setDirty(true);
    }
  }, []);

  const handleEditorEdit = useCallback(() => {
    setDirty(true);
  }, []);

  const drafts = draftsQuery.data ?? [];
  const totalAttachmentsBytes = attachments.reduce((sum, item) => sum + item.sizeBytes, 0);

  const saveDraftDisabled =
    !effectiveAccountId || !hasContent || saveDraftMutation.isPending || sendMailMutation.isPending;

  const sendDisabled = sendMailMutation.isPending || accounts.length === 0;
  const draftsIcon = useAnimatedIcon({ initial: true, hover: true });

  const attachIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !sendMailMutation.isPending,
  });

  const saveDraftIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !saveDraftDisabled,
  });

  const sendIcon = useAnimatedIcon({
    initial: true,
    hover: true,
    enabled: !sendDisabled,
  });

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-3xl" overlayClassName="bg-black/25 backdrop-blur-none">
        <DialogHeader>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <DialogTitle className="flex items-center gap-2 text-base font-semibold">
              <PenSquareIcon className="size-4 text-primary" aria-hidden="true" />
              {t("modal.title")}
            </DialogTitle>
            <Button
              type="button"
              variant="outline"
              size="xs"
              onClick={() => setShowDraftsPanel((prev) => !prev)}
              className="h-7 gap-1 px-2 text-[11px]"
              {...draftsIcon.triggerProps}
            >
              <FileTextIcon size={12} className="size-3" {...draftsIcon.iconProps} />
              <span>{t("modal.draftsToggle", { count: drafts.length })}</span>
            </Button>
          </div>
          <DialogDescription className="text-xs">{t("modal.description")}</DialogDescription>
        </DialogHeader>

        <DialogBody
          onDragOver={(e: DragEvent<HTMLDivElement>) => {
            e.preventDefault();
            setIsDraggingFiles(true);
          }}
          onDragLeave={() => setIsDraggingFiles(false)}
          onDrop={(e: DragEvent<HTMLDivElement>) => {
            e.preventDefault();
            setIsDraggingFiles(false);
            void appendFiles(e.dataTransfer.files);
          }}
          className="space-y-3"
        >
          {showDraftsPanel && (
            <div className="space-y-1.5 rounded-lg border border-border bg-muted/30 p-2.5 text-xs">
              {drafts.length === 0 ? (
                <p className="text-muted-foreground">{t("modal.noDrafts")}</p>
              ) : (
                drafts.map((draft) => (
                  <div
                    key={draft.id}
                    className="flex items-center justify-between gap-2 rounded-md border border-border/70 bg-background px-2.5 py-1.5"
                  >
                    <div className="min-w-0 flex-1">
                      <p className="truncate font-medium">{draft.subject.trim() || "(无主题)"}</p>
                      <p className="truncate text-[11px] text-muted-foreground">
                        {draft.to.join(", ") || "—"} · {formatRelativeTime(draft.updatedAt)}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1">
                      <Button
                        type="button"
                        variant="outline"
                        size="xs"
                        onClick={() => handleRestoreDraft(draft)}
                      >
                        {t("modal.restoreDraft")}
                      </Button>
                      <AnimatedIconButton
                        type="button"
                        variant="ghost"
                        size="icon-xs"
                        animateInitial={false}
                        aria-label={t("modal.deleteDraft")}
                        onClick={() => void handleDeleteDraft(draft.id)}
                        renderIcon={(iconProps) => (
                          <Trash2Icon
                            size={14}
                            className="size-3.5 text-destructive"
                            {...iconProps}
                          />
                        )}
                      />
                    </div>
                  </div>
                ))
              )}
            </div>
          )}

          {accounts.length === 0 ? (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertDescription className="text-xs">{t("modal.noAccount")}</AlertDescription>
            </Alert>
          ) : (
            <div className="flex items-center gap-2">
              <span className="w-16 shrink-0 text-xs font-medium text-muted-foreground">
                {t("modal.fromLabel")}
              </span>
              <Select
                value={effectiveAccountId}
                onValueChange={(value) => {
                  if (value) {
                    setAccountId(value);
                    setDirty(true);
                  }
                }}
              >
                <SelectTrigger aria-label={t("modal.fromLabel")} className="flex-1">
                  <SelectValue>
                    {selectedAccount
                      ? formatSenderOptionLabel(selectedAccount)
                      : effectiveAccountId}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {accounts.map((acc) => (
                    <SelectItem key={acc.id} value={acc.id}>
                      {formatSenderOptionLabel(acc)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              {!showCc && (
                <Button type="button" variant="ghost" size="xs" onClick={() => setShowCc(true)}>
                  {t("modal.ccToggle")}
                </Button>
              )}
              {!showBcc && (
                <Button type="button" variant="ghost" size="xs" onClick={() => setShowBcc(true)}>
                  {t("modal.bccToggle")}
                </Button>
              )}
            </div>
          )}

          <RecipientChipField
            id="compose-to-input"
            label={t("modal.toLabel")}
            placeholder={t("modal.toPlaceholder")}
            values={toList}
            draft={toDraft}
            disabled={sendMailMutation.isPending}
            onChange={(next) => {
              setToList(next);
              setDirty(true);
              setFormError(null);
            }}
            onDraftChange={(next) => {
              setToDraft(next);
              setDirty(true);
              setFormError(null);
            }}
          />

          {showCc && (
            <RecipientChipField
              id="compose-cc-input"
              label={t("modal.ccLabel")}
              placeholder={t("modal.toPlaceholder")}
              values={ccList}
              draft={ccDraft}
              disabled={sendMailMutation.isPending}
              onChange={(next) => {
                setCcList(next);
                setDirty(true);
                setFormError(null);
              }}
              onDraftChange={(next) => {
                setCcDraft(next);
                setDirty(true);
                setFormError(null);
              }}
            />
          )}

          {showBcc && (
            <RecipientChipField
              id="compose-bcc-input"
              label={t("modal.bccLabel")}
              placeholder={t("modal.toPlaceholder")}
              values={bccList}
              draft={bccDraft}
              disabled={sendMailMutation.isPending}
              onChange={(next) => {
                setBccList(next);
                setDirty(true);
                setFormError(null);
              }}
              onDraftChange={(next) => {
                setBccDraft(next);
                setDirty(true);
                setFormError(null);
              }}
            />
          )}

          <div className="space-y-1">
            <Input
              aria-label={t("modal.subjectLabel")}
              value={subject}
              disabled={sendMailMutation.isPending}
              onChange={(e) => {
                setSubject(e.currentTarget.value);
                setDirty(true);
              }}
              placeholder={t("modal.subjectPlaceholder")}
            />
          </div>

          <LexicalEmailEditor
            editorKey={editorSessionKey}
            editorRef={editorRef}
            initialHtml={initialHtml}
            placeholder={t("modal.editorPlaceholder")}
            disabled={sendMailMutation.isPending}
            onDirtyChange={handleEditorDirtyChange}
            onEdit={handleEditorEdit}
            onSubmitShortcut={handleSubmitShortcut}
          />

          <div
            className={`space-y-2 rounded-lg border border-dashed p-2.5 text-xs ${
              isDraggingFiles ? "border-primary bg-primary/5" : "border-border bg-muted/20"
            }`}
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  className="hidden"
                  onChange={(e) => {
                    void appendFiles(e.currentTarget.files);
                    e.currentTarget.value = "";
                  }}
                />
                <Button
                  type="button"
                  variant="outline"
                  size="xs"
                  disabled={sendMailMutation.isPending}
                  onClick={() => fileInputRef.current?.click()}
                  className="h-7 gap-1 px-2 text-xs"
                  {...attachIcon.triggerProps}
                >
                  <PaperclipIcon size={14} className="size-3.5" {...attachIcon.iconProps} />
                  <span>{t("modal.attachButton")}</span>
                </Button>
                <span className="text-[11px] text-muted-foreground">{t("modal.dropHint")}</span>
              </div>
              {attachments.length > 0 && (
                <span className="text-[11px] tabular-nums text-muted-foreground">
                  {formatBytes(totalAttachmentsBytes)} / 25 MB
                </span>
              )}
            </div>

            {attachments.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {attachments.map((att) => (
                  <Badge
                    key={att.id}
                    variant="secondary"
                    className="h-6 gap-1.5 rounded-md px-2 text-[11px]"
                  >
                    <span className="max-w-44 truncate font-medium">{att.filename}</span>
                    <span className="text-muted-foreground">{formatBytes(att.sizeBytes)}</span>
                    <ChipRemoveButton
                      disabled={sendMailMutation.isPending}
                      ariaLabel={t("modal.removeAttachment", {
                        name: att.filename,
                      })}
                      onClick={() => {
                        setAttachments((prev) => prev.filter((item) => item.id !== att.id));
                        setDirty(true);
                      }}
                    />
                  </Badge>
                ))}
              </div>
            )}
          </div>

          {formError && (
            <Alert variant="destructive">
              <AlertTriangleIcon className="size-4" aria-hidden="true" />
              <AlertDescription className="text-xs">{formError}</AlertDescription>
            </Alert>
          )}
        </DialogBody>

        <DialogFooter className="sm:justify-between">
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={saveDraftDisabled}
              onClick={() => void persistDraft()}
              className="gap-1.5"
              {...saveDraftIcon.triggerProps}
            >
              {saveDraftMutation.isPending ? (
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <SaveIcon size={14} className="size-3.5" {...saveDraftIcon.iconProps} />
              )}
              {saveDraftMutation.isPending ? t("modal.savingDraft") : t("modal.saveDraft")}
            </Button>
            {lastSavedHint && !dirty && (
              <span className="text-[11px] text-muted-foreground">{t("modal.draftSaved")}</span>
            )}
          </div>

          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={sendMailMutation.isPending}
              onClick={() => handleOpenChange(false)}
            >
              {t("modal.discardButton")}
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={sendDisabled}
              onClick={() => void handleSend()}
              className="gap-1.5"
              {...sendIcon.triggerProps}
            >
              {sendMailMutation.isPending ? (
                <Loader2Icon className="size-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <SendIcon size={14} className="size-3.5" {...sendIcon.iconProps} />
              )}
              {sendMailMutation.isPending ? t("modal.sendingButton") : t("modal.sendButton")}
            </Button>
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
