import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { A2uiSurface, MarkdownComponentContext, type ReactCatalogComponent } from "@a2ui/react";
import { MessageProcessor, type SurfaceModel } from "@a2ui/web_core";
import { RotateCcwIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { toast } from "@/components/ui/toast";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { extractA2uiValidationMeta, reportDiagnostic } from "@/lib/logger";
import { isDataRecord, isString, type DataRecord } from "@/lib/utils";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";
import {
  A2uiTuulikHostContext,
  getTuulikA2uiCatalogs,
  TUULIK_A2UI_CATALOG_ID,
  type AssistantComposeDraftPrefill,
} from "./a2ui-tuulik-catalog";
import { normalizeAndValidateA2uiSurfaceMessages } from "./a2ui-validation";
import styles from "./a2ui-surface-host.module.css";

function SafePlainMarkdown({ markdown }: { markdown: string }) {
  return <span className="whitespace-pre-wrap break-words">{markdown}</span>;
}

interface ActionExecutionState {
  message: string;
  status: string;
  undoToken: string | null;
  undone: boolean;
}

function normalizeSurfaceMessages(messages: readonly DataRecord[]): DataRecord[] {
  return messages.map((msg) => {
    const create = msg.createSurface;

    if (isDataRecord(create) && (!isString(create.catalogId) || !create.catalogId.trim())) {
      return {
        ...msg,
        createSurface: {
          ...create,
          catalogId: TUULIK_A2UI_CATALOG_ID,
        },
      };
    }

    return msg;
  });
}

function parseComposePrefill(context: DataRecord): AssistantComposeDraftPrefill {
  const rawTo = context.to;
  let to: string[] | undefined;

  if (Array.isArray(rawTo)) {
    to = rawTo.filter((item): item is string => isString(item) && item.trim().length > 0);
  } else if (isString(rawTo) && rawTo.trim().length > 0) {
    to = rawTo
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
  }

  const subject = isString(context.subject) ? context.subject : undefined;

  const bodyText = isString(context.bodyText)
    ? context.bodyText
    : isString(context.body)
      ? context.body
      : undefined;

  return {
    ...(to && to.length > 0 ? { to } : undefined),
    ...(subject !== undefined ? { subject } : undefined),
    ...(bodyText !== undefined ? { bodyText } : undefined),
  };
}

type SettingsTabId = "general" | "ai" | "rules" | "analytics" | "notifications" | "credentials";

function resolveSettingsTab(raw: string): SettingsTabId | undefined {
  switch (raw) {
    case "general":
    case "ai":
    case "rules":
    case "analytics":
    case "notifications":
    case "credentials":
      return raw;
    default:
      return undefined;
  }
}

export interface A2uiSurfaceHostProps {
  surfaceId: string;
  messages: DataRecord[];
  maskOtpInDisplay?: boolean;
  onOpenMessage?: (messageId: string) => void;
  onOpenComposeDraft?: (draft: AssistantComposeDraftPrefill) => void;
  onRenderInvalid?: (surfaceId: string) => void;
}

export function A2uiSurfaceHost({
  surfaceId,
  messages,
  maskOtpInDisplay = false,
  onOpenMessage,
  onOpenComposeDraft,
  onRenderInvalid,
}: A2uiSurfaceHostProps) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const router = useOptionalRouter();

  const [busy, setBusy] = React.useState(false);
  const busyRef = React.useRef(false);
  const [actionState, setActionState] = React.useState<ActionExecutionState | null>(null);
  const [undoBusy, setUndoBusy] = React.useState(false);

  const validation = React.useMemo(
    () => normalizeAndValidateA2uiSurfaceMessages(messages),
    [messages],
  );

  const normalizedMessages = React.useMemo(
    () => (validation.valid ? normalizeSurfaceMessages(validation.messages) : []),
    [validation],
  );

  const categoriesQuery = useQuery({
    queryKey: tuulikQueryKeys.categories(),
    queryFn: () => transport.listCategories(),
    staleTime: 60_000,
    enabled: validation.valid,
  });

  const invalidateWorkbenchAfterAction = React.useCallback(() => {
    void Promise.all([
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.messages() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.folderCountsAll() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.categories() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.rules() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.pendingApprovals() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.auditLogsAll() }),
    ]);
  }, [queryClient]);

  const dispatchHostAction = React.useCallback(
    async (actionName: string, context: DataRecord) => {
      if (actionName === "open_message") {
        const messageId = context.messageId;

        if (isString(messageId) && messageId.trim().length > 0) {
          onOpenMessage?.(messageId.trim());
        }

        return;
      }

      if (actionName === "open_compose_draft") {
        onOpenComposeDraft?.(parseComposePrefill(context));

        return;
      }

      if (actionName === "open_settings") {
        const rawTab = isString(context.tab) ? context.tab : "";
        const tab = resolveSettingsTab(rawTab) ?? "general";
        void router?.navigate({
          to: "/settings",
          search: { tab },
        });

        return;
      }

      if (!transport.executeAssistantA2uiAction || busyRef.current) {
        return;
      }

      busyRef.current = true;
      setBusy(true);

      try {
        const res = await transport.executeAssistantA2uiAction({
          surfaceId,
          actionName,
          context,
        });

        setActionState({
          message: res.message,
          status: res.status,
          undoToken: res.undoToken ?? null,
          undone: false,
        });
        toast.add({ type: "success", title: res.message });
        invalidateWorkbenchAfterAction();
      } catch (err) {
        const msg = err instanceof Error ? err.message : "执行操作失败";
        toast.add({ type: "error", title: msg });
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [
      invalidateWorkbenchAfterAction,
      onOpenComposeDraft,
      onOpenMessage,
      router,
      surfaceId,
      transport,
    ],
  );

  const handleUndo = React.useCallback(async () => {
    const token = actionState?.undoToken;

    if (!token || undoBusy || actionState.undone) {
      return;
    }

    setUndoBusy(true);

    try {
      await transport.undoAuditAction({ undoToken: token });
      setActionState((prev) => (prev ? { ...prev, undone: true, message: "已撤销操作" } : prev));
      toast.add({ type: "success", title: "已撤销操作" });
      invalidateWorkbenchAfterAction();
    } catch (err) {
      const msg = err instanceof Error ? err.message : "撤销失败";
      toast.add({ type: "error", title: msg });
    } finally {
      setUndoBusy(false);
    }
  }, [actionState, invalidateWorkbenchAfterAction, transport, undoBusy]);

  const rendered = React.useMemo<{
    surface: SurfaceModel<ReactCatalogComponent> | null;
    errorText: string | null;
  }>(() => {
    if (!validation.valid) {
      return { surface: null, errorText: null };
    }

    try {
      const processor = new MessageProcessor(getTuulikA2uiCatalogs(), async (action) => {
        const context: DataRecord = isDataRecord(action.context) ? action.context : {};
        await dispatchHostAction(action.name, context);
      });

      // SAFETY: validateA2uiSurfaceMessages verified message shape and allowlisted component names before passing into MessageProcessor.
      const typedMessages = normalizedMessages as Parameters<typeof processor.processMessages>[0];
      processor.processMessages(typedMessages);

      return {
        surface: processor.model.getSurface(surfaceId) ?? null,
        errorText: null,
      };
    } catch (err) {
      return {
        surface: null,
        errorText: err instanceof Error ? err.message : "A2UI 渲染失败",
      };
    }
  }, [dispatchHostAction, normalizedMessages, surfaceId, validation.valid]);

  const categories = React.useMemo(
    () => (categoriesQuery.data ?? []).map((c) => ({ id: c.id, name: c.name })),
    [categoriesQuery.data],
  );

  const hostContextValue = React.useMemo(
    () => ({
      maskOtpInDisplay,
      categories,
      busy,
      executedAction: actionState && !actionState.undone ? actionState.status : null,
      dispatchHostAction,
    }),
    [actionState, busy, categories, dispatchHostAction, maskOtpInDisplay],
  );

  const diagnosticErrorText = !validation.valid
    ? validation.reason
    : (rendered.errorText ?? (!rendered.surface ? "empty surface model" : null));

  const reportedSigRef = React.useRef<string | null>(null);

  React.useEffect(() => {
    if (!diagnosticErrorText) {
      return;
    }

    const sig = `${surfaceId}:${diagnosticErrorText}`;

    if (reportedSigRef.current !== sig) {
      reportedSigRef.current = sig;
      const meta = extractA2uiValidationMeta(diagnosticErrorText);
      const code = validation.valid ? "a2ui.zod_validation_failed" : "a2ui.validation_rejected";

      reportDiagnostic(transport, {
        code,
        level: "warning",
        message: `${meta.component}: ${meta.issueCodes}`,
        fingerprint: `${code}:${meta.component}:${meta.issuePaths}:${meta.issueCodes}`,
        tags: {
          component: meta.component,
          issuePaths: meta.issuePaths,
          issueCodes: meta.issueCodes,
          catalogId: TUULIK_A2UI_CATALOG_ID,
          surfaceStage: validation.valid ? "render" : "validate",
        },
      });
    }

    onRenderInvalid?.(surfaceId);
  }, [diagnosticErrorText, onRenderInvalid, surfaceId, transport, validation.valid]);

  if (diagnosticErrorText || !rendered.surface) {
    // Silent degradation: never expose raw Zod or schema errors in chat UI.
    return null;
  }

  return (
    <div
      data-slot="a2ui-surface-host"
      data-surface-id={surfaceId}
      className={`${styles.a2uiSurfaceHost} rounded-lg border border-border bg-card p-2.5 text-xs`}
    >
      <A2uiTuulikHostContext.Provider value={hostContextValue}>
        <MarkdownComponentContext.Provider value={SafePlainMarkdown}>
          <A2uiSurface surface={rendered.surface} />
        </MarkdownComponentContext.Provider>
      </A2uiTuulikHostContext.Provider>
      {actionState && (
        <div className="mt-2 flex items-center justify-between gap-2 border-t border-border/60 pt-1.5 text-[11px] text-muted-foreground">
          <div className="flex min-w-0 items-center gap-1.5">
            {actionState.status === "queued_for_approval" && (
              <Badge
                variant="secondary"
                className="h-4 shrink-0 border-amber-500/35 bg-amber-500/10 px-1.5 text-[10px] text-amber-700 dark:text-amber-300"
              >
                待审批
              </Badge>
            )}
            <span className="truncate">{actionState.message}</span>
          </div>
          {actionState.undoToken && !actionState.undone && (
            <Button
              type="button"
              size="xs"
              variant="ghost"
              data-testid="a2ui-undo-btn"
              disabled={undoBusy}
              className="h-5 shrink-0 gap-1 px-1.5 text-[11px]"
              onClick={() => void handleUndo()}
            >
              <RotateCcwIcon className="size-3" aria-hidden="true" />
              <span>撤销</span>
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
