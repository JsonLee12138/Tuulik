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
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { toast } from "@/components/ui/toast";
import { getCategoryDotClass } from "@/lib/format";
import { getLocalizedCategoryName } from "@/lib/i18n-labels";
import { cn } from "@/lib/utils";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import {
  useCreateCategory,
  useDeleteCategory,
  useUpdateCategory,
} from "@/services/queries/workbench";
import type { CategorySummary, UrgencyLevel } from "@/services/transport";

const COLOR_TOKEN_OPTIONS = [
  "rose",
  "sky",
  "indigo",
  "amber",
  "teal",
  "emerald",
  "slate",
] as const;

const URGENCY_OPTIONS: UrgencyLevel[] = ["instant", "digest", "silent"];

export interface CategoryEditorDialogProps {
  mode: "create" | "edit" | null;
  target: CategorySummary | null;
  onClose: () => void;
}

export function CategoryEditorDialog({
  mode,
  target,
  onClose,
}: CategoryEditorDialogProps) {
  const { t } = useTranslation(["dialogs", "common"]);
  const createMutation = useCreateCategory();
  const updateMutation = useUpdateCategory();

  const open = mode !== null;
  const sessionKey = `${mode ?? "closed"}:${target?.id ?? "new"}`;
  const [prevSessionKey, setPrevSessionKey] = useState(sessionKey);

  const [name, setName] = useState(() =>
    mode === "edit" && target
      ? getLocalizedCategoryName(target.id, target.name)
      : "",
  );
  const [descriptionPrompt, setDescriptionPrompt] = useState(() =>
    mode === "edit" && target ? (target.descriptionPrompt ?? "") : "",
  );
  const [defaultUrgency, setDefaultUrgency] = useState<UrgencyLevel>(() =>
    mode === "edit" && target ? target.defaultUrgency : "digest",
  );
  const [defaultMerge, setDefaultMerge] = useState<boolean>(() =>
    mode === "edit" && target ? Boolean(target.defaultMerge) : true,
  );
  const [colorToken, setColorToken] = useState<string>(() =>
    mode === "edit" && target ? target.colorToken : "sky",
  );
  const [confirmingEdit, setConfirmingEdit] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  if (sessionKey !== prevSessionKey) {
    setPrevSessionKey(sessionKey);
    setName(
      mode === "edit" && target
        ? getLocalizedCategoryName(target.id, target.name)
        : "",
    );
    setDescriptionPrompt(
      mode === "edit" && target ? (target.descriptionPrompt ?? "") : "",
    );
    setDefaultUrgency(
      mode === "edit" && target ? target.defaultUrgency : "digest",
    );
    setDefaultMerge(
      mode === "edit" && target ? Boolean(target.defaultMerge) : true,
    );
    setColorToken(mode === "edit" && target ? target.colorToken : "sky");
    setConfirmingEdit(false);
    setFormError(null);
  }

  const isPending = createMutation.isPending || updateMutation.isPending;

  const handleOpenChange = (nextOpen: boolean) => {
    if (!nextOpen && !isPending) {
      onClose();
    }
  };

  const executeSave = async () => {
    const trimmedName = name.trim();
    if (!trimmedName) {
      setFormError(t("dialogs:categoryEditor.nameRequired"));
      setConfirmingEdit(false);
      return;
    }

    setFormError(null);
    try {
      if (mode === "create") {
      const created = await createMutation.mutateAsync({
        name: trimmedName,
        descriptionPrompt: descriptionPrompt.trim(),
        defaultUrgency,
        defaultMerge,
        colorToken,
      });
        toast.add({
          type: "success",
          title: t("dialogs:categoryEditor.toastCreatedTitle"),
          description: t("dialogs:categoryEditor.toastCreatedDesc", {
            name: created.name,
          }),
        });
        onClose();
      } else if (mode === "edit" && target) {
        const updated = await updateMutation.mutateAsync({
          categoryId: target.id,
          name: trimmedName,
          descriptionPrompt: descriptionPrompt.trim(),
          defaultUrgency,
          defaultMerge,
          colorToken,
        });
        toast.add({
          type: "success",
          title: t("dialogs:categoryEditor.toastUpdatedTitle"),
          description: t("dialogs:categoryEditor.toastUpdatedDesc", {
            name: updated.name,
          }),
        });
        onClose();
      }
    } catch (error) {
      setConfirmingEdit(false);
      setFormError(
        sanitizeCredentialError(
          error,
          undefined,
          t("dialogs:categoryEditor.saveErrorFallback"),
        ),
      );
    }
};

  const handlePrimarySubmit = () => {
    if (isPending) {
      return;
    }
    const trimmedName = name.trim();
    if (!trimmedName) {
      setFormError(t("dialogs:categoryEditor.nameRequired"));
      return;
    }
    if (mode === "edit" && !confirmingEdit) {
      setFormError(null);
      setConfirmingEdit(true);
      return;
    }
    void executeSave();
  };

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>
            {mode === "edit"
              ? t("dialogs:categoryEditor.editTitle")
              : t("dialogs:categoryEditor.createTitle")}
          </DialogTitle>
          <DialogDescription>
            {mode === "edit"
              ? t("dialogs:categoryEditor.editDescription")
              : t("dialogs:categoryEditor.createDescription")}
          </DialogDescription>
        </DialogHeader>

        <DialogBody className="space-y-4">
          {formError && (
            <Alert variant="destructive" className="py-2.5">
              <AlertTitle className="text-xs font-semibold">
                {t("dialogs:categoryEditor.saveErrorTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs">{formError}</AlertDescription>
            </Alert>
          )}

          {confirmingEdit && mode === "edit" && (
            <Alert className="border-amber-500/35 bg-amber-500/10 py-2.5">
              <AlertTitle className="text-xs font-semibold">
                {t("dialogs:categoryEditor.confirmEditTitle")}
              </AlertTitle>
              <AlertDescription className="text-xs">
                {t("dialogs:categoryEditor.confirmEditDescription", {
                  name: name.trim(),
                })}
              </AlertDescription>
            </Alert>
          )}

          <div className="space-y-1.5">
            <label
              htmlFor="category-editor-name"
              className="text-xs font-medium text-foreground"
            >
              {t("dialogs:categoryEditor.nameLabel")}
            </label>
            <Input
              id="category-editor-name"
              value={name}
              disabled={isPending || confirmingEdit}
              onChange={(event) => setName(event.currentTarget.value)}
              placeholder={t("dialogs:categoryEditor.namePlaceholder")}
              maxLength={48}
            />
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="category-editor-prompt"
              className="text-xs font-medium text-foreground"
            >
              {t("dialogs:categoryEditor.promptLabel")}
            </label>
            <Textarea
              id="category-editor-prompt"
              rows={3}
              value={descriptionPrompt}
              disabled={isPending || confirmingEdit}
              onChange={(event) => setDescriptionPrompt(event.currentTarget.value)}
              placeholder={t("dialogs:categoryEditor.promptPlaceholder")}
              maxLength={500}
            />
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <label
                htmlFor="category-editor-urgency"
                className="text-xs font-medium text-foreground"
              >
                {t("dialogs:categoryEditor.urgencyLabel")}
              </label>
              <Select
                value={defaultUrgency}
                disabled={isPending || confirmingEdit}
                onValueChange={(next) => {
                  if (next !== null) {
                    setDefaultUrgency(next as UrgencyLevel);
                  }
                }}
              >
                <SelectTrigger
                  id="category-editor-urgency"
                  aria-label={t("dialogs:categoryEditor.urgencyLabel")}
                  className="h-9 w-full text-xs"
                >
                  <SelectValue>
                    {defaultUrgency === "instant"
                      ? t("dialogs:categoryEditor.urgencyOptions.instant")
                      : defaultUrgency === "digest"
                        ? t("dialogs:categoryEditor.urgencyOptions.digest")
                        : t("dialogs:categoryEditor.urgencyOptions.silent")}
                  </SelectValue>
                </SelectTrigger>
                <SelectContent>
                  {URGENCY_OPTIONS.map((option) => (
                    <SelectItem key={option} value={option}>
                      {option === "instant"
                        ? t("dialogs:categoryEditor.urgencyOptions.instant")
                        : option === "digest"
                          ? t("dialogs:categoryEditor.urgencyOptions.digest")
                          : t("dialogs:categoryEditor.urgencyOptions.silent")}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <span className="text-xs font-medium text-foreground">
                {t("dialogs:categoryEditor.colorLabel")}
              </span>
              <div className="flex flex-wrap items-center gap-1.5 pt-1">
                {COLOR_TOKEN_OPTIONS.map((token) => {
                  const selected = colorToken === token;
                  return (
                    <button
                      key={token}
                      type="button"
                      disabled={isPending || confirmingEdit}
                      aria-label={token}
                      aria-pressed={selected}
                      onClick={() => setColorToken(token)}
                      className={cn(
                        "flex size-6 items-center justify-center rounded-full border transition-transform",
                        selected
                          ? "scale-110 border-foreground ring-2 ring-ring/40"
                          : "border-border hover:scale-105",
                      )}
                    >
                      <span
                        className={cn("size-3.5 rounded-full", getCategoryDotClass(token))}
                      />
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          <div className="flex items-center justify-between gap-3 rounded-lg border border-border bg-muted/30 px-3 py-2.5">
            <div className="space-y-0.5">
              <span className="text-xs font-medium text-foreground">
                {t("dialogs:categoryEditor.defaultMergeLabel")}
              </span>
              <p className="text-[11px] text-muted-foreground">
                {t("dialogs:categoryEditor.defaultMergeDesc")}
              </p>
            </div>
            <Switch
              aria-label={t("dialogs:categoryEditor.defaultMergeLabel")}
              checked={defaultMerge}
              disabled={isPending || confirmingEdit}
              onCheckedChange={(checked) => setDefaultMerge(Boolean(checked))}
            />
          </div>
        </DialogBody>

        <DialogFooter className="gap-2 sm:justify-end">
          {confirmingEdit ? (
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={isPending}
                onClick={() => setConfirmingEdit(false)}
              >
                {t("dialogs:categoryEditor.backToEdit")}
              </Button>
              <Button
                type="button"
                size="sm"
                disabled={isPending}
                onClick={() => void executeSave()}
              >
                {isPending && (
                  <Loader2Icon className="mr-1.5 size-3.5 animate-spin" aria-hidden="true" />
                )}
                {t("dialogs:categoryEditor.confirmEditSubmit")}
              </Button>
            </>
          ) : (
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={isPending}
                onClick={onClose}
              >
                {t("dialogs:common.cancel")}
              </Button>
              <Button
                type="button"
                size="sm"
                disabled={isPending}
                onClick={handlePrimarySubmit}
              >
                {isPending && (
                  <Loader2Icon className="mr-1.5 size-3.5 animate-spin" aria-hidden="true" />
                )}
                {mode === "edit"
                  ? t("dialogs:categoryEditor.reviewEditButton")
                  : t("dialogs:categoryEditor.createSubmitButton")}
              </Button>
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export interface DeleteCategoryDialogProps {
  target: CategorySummary | null;
  categories: CategorySummary[];
  onClose: () => void;
  onDeleted: (deletedId: string, fallbackId: string) => void;
}

export function DeleteCategoryDialog({
  target,
  categories,
  onClose,
  onDeleted,
}: DeleteCategoryDialogProps) {
  const { t } = useTranslation(["dialogs", "common"]);
  const deleteMutation = useDeleteCategory();
  const candidates = categories.filter((cat) => cat.id !== target?.id);
  const defaultFallback =
    candidates.find((cat) => cat.id === "work")?.id ?? candidates[0]?.id ?? "";

  const [prevTargetId, setPrevTargetId] = useState<string | null>(target?.id ?? null);
  const [fallbackCategoryId, setFallbackCategoryId] = useState<string>(defaultFallback);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  if ((target?.id ?? null) !== prevTargetId) {
    setPrevTargetId(target?.id ?? null);
    setFallbackCategoryId(defaultFallback);
    setDeleteError(null);
  }

  const resolvedFallbackId =
    candidates.some((c) => c.id === fallbackCategoryId)
      ? fallbackCategoryId
      : defaultFallback;

  const handleOpenChange = (open: boolean) => {
    if (!open && !deleteMutation.isPending) {
      setDeleteError(null);
      onClose();
    }
  };

  const handleConfirmDelete = async () => {
    if (!target || deleteMutation.isPending || candidates.length === 0) {
      return;
    }
    setDeleteError(null);
    try {
      const result = await deleteMutation.mutateAsync({
        categoryId: target.id,
        fallbackCategoryId: resolvedFallbackId || undefined,
      });
      toast.add({
        type: "success",
        title: t("dialogs:deleteCategory.toastDeletedTitle"),
        description: t("dialogs:deleteCategory.toastDeletedDesc", {
          name: getLocalizedCategoryName(target.id, target.name),
          count: result.reassignedMessageCount,
        }),
      });
      onDeleted(target.id, result.fallbackCategoryId);
      onClose();
    } catch (error) {
      setDeleteError(
        sanitizeCredentialError(
          error,
          undefined,
          t("dialogs:deleteCategory.errorFallback"),
        ),
      );
    }
  };

  return (
    <Dialog open={target !== null} onOpenChange={handleOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{t("dialogs:deleteCategory.title")}</DialogTitle>
          <DialogDescription>
            {target
              ? t("dialogs:deleteCategory.description", {
                  name: getLocalizedCategoryName(target.id, target.name),
                })
              : null}
          </DialogDescription>
        </DialogHeader>

        {(deleteError || candidates.length > 0) && (
          <DialogBody className="space-y-4">
            {deleteError && (
              <Alert variant="destructive" className="py-2.5">
                <AlertTitle className="text-xs font-semibold">
                  {t("dialogs:deleteCategory.errorTitle")}
                </AlertTitle>
                <AlertDescription className="text-xs">{deleteError}</AlertDescription>
              </Alert>
            )}

            {candidates.length > 0 && (
              <div className="space-y-1.5">
                <label
                  htmlFor="delete-category-fallback"
                  className="text-xs font-medium text-foreground"
                >
                  {t("dialogs:deleteCategory.fallbackLabel")}
                </label>
                <Select
                  value={resolvedFallbackId}
                  disabled={deleteMutation.isPending}
                  onValueChange={(next) => {
                    if (next !== null) {
                      setFallbackCategoryId(next);
                    }
                  }}
                >
                  <SelectTrigger
                    id="delete-category-fallback"
                    aria-label={t("dialogs:deleteCategory.fallbackLabel")}
                    className="h-9 w-full text-xs"
                  >
                    <SelectValue>
                      {(() => {
                        const chosen = candidates.find(
                          (c) => c.id === resolvedFallbackId,
                        );
                        return chosen
                          ? getLocalizedCategoryName(chosen.id, chosen.name)
                          : resolvedFallbackId;
                      })()}
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent>
                    {candidates.map((candidate) => (
                      <SelectItem key={candidate.id} value={candidate.id}>
                        {getLocalizedCategoryName(candidate.id, candidate.name)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            )}
          </DialogBody>
        )}

        <DialogFooter className="gap-2 sm:justify-end">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={deleteMutation.isPending}
            onClick={onClose}
          >
            {t("dialogs:common.cancel")}
          </Button>
          <Button
            type="button"
            variant="destructive"
            size="sm"
            disabled={deleteMutation.isPending || candidates.length === 0}
            onClick={() => void handleConfirmDelete()}
          >
            {deleteMutation.isPending && (
              <Loader2Icon className="mr-1.5 size-3.5 animate-spin" aria-hidden="true" />
            )}
            {t("dialogs:deleteCategory.confirmButton")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
