import * as React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { A2uiSurface, MarkdownComponentContext, type ReactCatalogComponent } from "@a2ui/react";
import { MessageProcessor, RELAXED_VALIDATION, type SurfaceModel } from "@a2ui/web_core";
import { CheckCircle2Icon, RotateCcwIcon, WrenchIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { toast } from "@/components/ui/toast";
import { useOptionalRouter } from "@/hooks/use-optional-router";
import { extractErrorMessage } from "@/lib/error";
import { extractA2uiValidationMeta, reportDiagnostic } from "@/lib/logger";
import { isDataRecord, isString, type DataRecord } from "@/lib/utils";
import { tuulikQueryKeys } from "@/services/queries/workbench";
import { useTuulikTransport } from "@/services/transport/context";
import type { A2uiSurfaceActionState, ExecuteAssistantA2uiActionInput } from "@/services/transport";
import {
  A2uiTuulikHostContext,
  getTuulikA2uiCatalogs,
  TUULIK_A2UI_CATALOG_ID,
  type AssistantComposeDraftPrefill,
} from "./a2ui-tuulik-catalog";
import { normalizeAndValidateA2uiSurfaceMessages } from "./a2ui-validation";
import { AssistantMarkdown } from "./assistant-markdown";
import styles from "./a2ui-surface-host.module.css";

function SafeRichMarkdown({ markdown }: { markdown: string }) {
  const { maskOtpInDisplay } = React.useContext(A2uiTuulikHostContext);

  return <AssistantMarkdown content={markdown} maskOtpInDisplay={maskOtpInDisplay} />;
}

function actionStateSignature(state: A2uiSurfaceActionState | null | undefined): string {
  if (!state) {
    return "";
  }

  return `${state.actionName}|${state.status}|${state.undone ? "1" : "0"}|${state.undoToken ?? ""}|${state.approvalId ?? ""}|${state.message}`;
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
  assistantMessageId?: string;
  surfaceId: string;
  messages: DataRecord[];
  initialActionState?: A2uiSurfaceActionState | null;
  onActionStateChange?: (next: A2uiSurfaceActionState) => void;
  maskOtpInDisplay?: boolean;
  onOpenMessage?: (messageId: string) => void;
  onOpenComposeDraft?: (draft: AssistantComposeDraftPrefill) => void;
  onRenderInvalid?: (surfaceId: string) => void;
  onRequestAiRepair?: (repairPrompt: string) => void | Promise<void>;
}

export function A2uiSurfaceHost({
  assistantMessageId,
  surfaceId,
  messages,
  initialActionState,
  onActionStateChange,
  maskOtpInDisplay = false,
  onOpenMessage,
  onOpenComposeDraft,
  onRenderInvalid,
  onRequestAiRepair,
}: A2uiSurfaceHostProps) {
  const transport = useTuulikTransport();
  const queryClient = useQueryClient();
  const router = useOptionalRouter();

  const [busy, setBusy] = React.useState(false);
  const busyRef = React.useRef(false);

  const [actionState, setActionState] = React.useState<A2uiSurfaceActionState | null>(
    () => initialActionState ?? null,
  );

  const onActionStateChangeRef = React.useRef(onActionStateChange);

  React.useEffect(() => {
    onActionStateChangeRef.current = onActionStateChange;
  }, [onActionStateChange]);

  const initialStateSig = actionStateSignature(initialActionState);
  const prevInitialStateSigRef = React.useRef(initialStateSig);

  React.useEffect(() => {
    if (prevInitialStateSigRef.current !== initialStateSig) {
      prevInitialStateSigRef.current = initialStateSig;
      setActionState(initialActionState ?? null);
    }
  }, [initialActionState, initialStateSig]);

  const [actionError, setActionError] = React.useState<{
    actionName: string;
    message: string;
  } | null>(null);

  const [repairBusy, setRepairBusy] = React.useState(false);
  const repairBusyRef = React.useRef(false);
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

  const accountsQuery = useQuery({
    queryKey: tuulikQueryKeys.accounts(),
    queryFn: () => transport.listAccounts(),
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
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.daemonStatus() }),
      queryClient.invalidateQueries({ queryKey: tuulikQueryKeys.auditLogsAll() }),
      queryClient.invalidateQueries({ queryKey: ["assistant-thread-auto"] }),
    ]);
  }, [queryClient]);

  const dispatchHostAction = React.useCallback(
    async (actionName: string, context: DataRecord, options?: { confirmedInUi?: boolean }) => {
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
      setActionError(null);

      try {
        const payload: ExecuteAssistantA2uiActionInput = {
          ...(assistantMessageId ? { assistantMessageId } : undefined),
          surfaceId,
          actionName,
          context,
        };

        if (options?.confirmedInUi) {
          payload.confirmedInUi = true;
        }

        const res = await transport.executeAssistantA2uiAction(payload);

        const nextState: A2uiSurfaceActionState = {
          actionName,
          message: res.message,
          status: res.status,
          undoToken: res.undoToken ?? null,
          approvalId: res.approvalId ?? null,
          undone: false,
          executedAt: new Date().toISOString(),
        };

        setActionState(nextState);
        onActionStateChangeRef.current?.(nextState);
        toast.add({
          type: res.alreadyExecuted ? "info" : "success",
          title: res.message,
        });
        invalidateWorkbenchAfterAction();
      } catch (err) {
        const msg = extractErrorMessage(err, "执行操作失败");
        setActionError({ actionName, message: msg });
        toast.add({ type: "error", title: msg });
      } finally {
        busyRef.current = false;
        setBusy(false);
      }
    },
    [
      assistantMessageId,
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

      const nextState: A2uiSurfaceActionState = {
        ...actionState,
        undone: true,
        message: "已撤销操作",
      };

      setActionState(nextState);
      onActionStateChangeRef.current?.(nextState);
      toast.add({ type: "success", title: "已撤销操作" });
      invalidateWorkbenchAfterAction();
    } catch (err) {
      const msg = extractErrorMessage(err, "撤销失败");
      toast.add({ type: "error", title: msg });
    } finally {
      setUndoBusy(false);
    }
  }, [actionState, invalidateWorkbenchAfterAction, transport, undoBusy]);

  const rendered = React.useMemo<{
    processor: MessageProcessor<ReactCatalogComponent> | null;
    surface: SurfaceModel<ReactCatalogComponent> | null;
    errorText: string | null;
  }>(() => {
    if (!validation.valid) {
      return { processor: null, surface: null, errorText: null };
    }

    try {
      const processor = new MessageProcessor(
        getTuulikA2uiCatalogs(),
        async (action) => {
          const context: DataRecord = isDataRecord(action.context) ? action.context : {};
          await dispatchHostAction(action.name, context);
        },
        { validationConfig: RELAXED_VALIDATION },
      );

      // SAFETY: validateA2uiSurfaceMessages verified message shape and allowlisted component names before passing into MessageProcessor.
      const typedMessages = normalizedMessages as Parameters<typeof processor.processMessages>[0];
      processor.processMessages(typedMessages);

      return {
        processor,
        surface: processor.model.getSurface(surfaceId) ?? null,
        errorText: null,
      };
    } catch (err) {
      return {
        processor: null,
        surface: null,
        errorText: err instanceof Error ? err.message : "A2UI 渲染失败",
      };
    }
  }, [dispatchHostAction, normalizedMessages, surfaceId, validation.valid]);

  React.useEffect(() => {
    const processor = rendered.processor;

    if (!processor || !rendered.surface) {
      return;
    }

    const derivedStatus = !actionState
      ? busy
        ? "executing"
        : "idle"
      : actionState.undone
        ? "undone"
        : actionState.status;

    try {
      // SAFETY: valid A2UI v1.0 updateDataModel message targeting host-owned /_tuulik namespace.
      const patch = [
        {
          version: "1.0",
          updateDataModel: {
            surfaceId,
            path: "/_tuulik",
            value: {
              status: derivedStatus,
              executed: Boolean(actionState && !actionState.undone),
              undone: Boolean(actionState?.undone),
              busy,
              actionName: actionState?.actionName ?? "",
              message: actionState?.message ?? "",
            },
          },
        },
      ] as Parameters<typeof processor.processMessages>[0];

      processor.processMessages(patch);
    } catch {
      // Surface may have been torn down; ignore best-effort state projection.
    }
  }, [actionState, busy, rendered.processor, rendered.surface, surfaceId]);

  const categories = React.useMemo(
    () => (categoriesQuery.data ?? []).map((c) => ({ id: c.id, name: c.name })),
    [categoriesQuery.data],
  );

  const accounts = React.useMemo(
    () =>
      (accountsQuery.data ?? []).map((a) => ({
        id: a.id,
        email: a.email,
        providerId: a.providerId,
      })),
    [accountsQuery.data],
  );

  const hostContextValue = React.useMemo(
    () => ({
      maskOtpInDisplay,
      categories,
      accounts,
      busy,
      executedAction:
        actionState &&
        !actionState.undone &&
        (actionState.status === "executed" || actionState.status === "queued_for_approval")
          ? actionState.status
          : null,
      dispatchHostAction,
    }),
    [accounts, actionState, busy, categories, dispatchHostAction, maskOtpInDisplay],
  );

  const handleAiRepair = React.useCallback(
    async (params: {
      kind: "unsupported_component" | "action_failed";
      target: string;
      errorCode: string;
      message: string;
    }) => {
      if (repairBusyRef.current) {
        return;
      }

      repairBusyRef.current = true;
      setRepairBusy(true);

      try {
        reportDiagnostic(transport, {
          code:
            params.kind === "unsupported_component"
              ? "a2ui.validation_rejected"
              : "a2ui.action_execution_failed",
          level: "warning",
          message: `${params.target}: ${params.errorCode}`,
          fingerprint: `repair:${params.kind}:${params.target}:${params.errorCode}`,
          tags: {
            component: params.target,
            issueCodes: params.errorCode,
            source: "ai_repair_button",
          },
        });

        const lessonText =
          params.kind === "unsupported_component"
            ? `避免使用不受支持的 A2UI 组件 ${params.target}，请改用受支持组件或 Markdown 文本。`
            : `调用 ${params.target} 时避免出现以下错误：${params.message}`;

        try {
          await transport.recordAssistantRepairLesson?.({
            kind: params.kind,
            target: params.target,
            errorCode: params.errorCode,
            lesson: lessonText,
          });
        } catch {
          // Best-effort persistence: still continue the AI repair turn.
        }

        const repairPrompt =
          params.kind === "unsupported_component"
            ? `上一条 A2UI 卡片使用了当前暂不支持的组件「${params.target}」，无法渲染。请改用受支持的 A2UI 组件或 Markdown 重新输出。`
            : `上一条 A2UI 卡片执行「${params.target}」失败，错误信息：${params.message}。请检查参数并重新生成正确的 A2UI 卡片。`;

        await onRequestAiRepair?.(repairPrompt);
      } finally {
        repairBusyRef.current = false;
        setRepairBusy(false);
      }
    },
    [onRequestAiRepair, transport],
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
    const meta = extractA2uiValidationMeta(diagnosticErrorText ?? "unknown");
    const targetName = meta.component !== "unknown" ? meta.component : "A2UI";

    const noticeText =
      meta.component !== "unknown"
        ? `当前暂不支持该组件渲染（${meta.component}）`
        : "当前暂不支持该卡片渲染";

    return (
      <div
        data-testid="a2ui-render-error"
        className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-amber-500/35 bg-amber-500/5 px-2.5 py-2 text-[11px] text-foreground"
      >
        <span className="min-w-0 flex-1 break-words text-muted-foreground">{noticeText}</span>
        <Button
          type="button"
          size="xs"
          variant="outline"
          disabled={repairBusy}
          className="h-6 shrink-0 gap-1 px-2 text-[11px]"
          onClick={() => {
            void handleAiRepair({
              kind: "unsupported_component",
              target: targetName,
              errorCode: meta.issueCodes,
              message: noticeText,
            });
          }}
        >
          <WrenchIcon className="size-3" aria-hidden="true" />
          <span>AI 修复</span>
        </Button>
      </div>
    );
  }

  return (
    <div
      data-slot="a2ui-surface-host"
      data-surface-id={surfaceId}
      className={`${styles.a2uiSurfaceHost} rounded-lg border border-border bg-card p-2.5 text-xs`}
    >
      <A2uiTuulikHostContext.Provider value={hostContextValue}>
        <MarkdownComponentContext.Provider value={SafeRichMarkdown}>
          <A2uiSurface surface={rendered.surface} />
        </MarkdownComponentContext.Provider>
      </A2uiTuulikHostContext.Provider>
      {actionError && (
        <div
          data-testid="a2ui-action-error"
          className="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-md border border-destructive/35 bg-destructive/5 px-2 py-1.5 text-[11px]"
        >
          <span className="min-w-0 flex-1 break-words text-destructive">{actionError.message}</span>
          <Button
            type="button"
            size="xs"
            variant="outline"
            disabled={repairBusy}
            className="h-6 shrink-0 gap-1 px-2 text-[11px]"
            onClick={() => {
              void handleAiRepair({
                kind: "action_failed",
                target: actionError.actionName,
                errorCode: "action_execution_failed",
                message: actionError.message,
              });
            }}
          >
            <WrenchIcon className="size-3" aria-hidden="true" />
            <span>AI 修复</span>
          </Button>
        </div>
      )}
      {actionState && (
        <div
          data-testid="a2ui-action-status"
          data-status={actionState.undone ? "undone" : actionState.status}
          className="mt-2 flex items-center justify-between gap-2 border-t border-border/60 pt-1.5 text-[11px] text-muted-foreground"
        >
          <div className="flex min-w-0 items-center gap-1.5">
            {actionState.status === "executed" && !actionState.undone && (
              <CheckCircle2Icon
                className="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
                aria-hidden="true"
              />
            )}
            {actionState.status === "queued_for_approval" && !actionState.undone && (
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
