import { useCallback, useEffect, useRef, useState } from "react";
import { useRouter } from "@tanstack/react-router";
import { toast } from "@/components/ui/toast";
import {
  claimBatchTriageTerminalToast,
  getBatchTriageProgressSnapshot,
  setBatchTriageProgressSnapshot,
  subscribeBatchTriageProgress,
  type BatchTriageProgressEvent,
} from "@/hooks/use-daemon-events";
import { i18n } from "@/lib/i18n";
import type { BatchTriageScope } from "@/services/transport";
import { useTuulikTransport } from "@/services/transport/context";

export function useBatchTriage(options?: {
  accountId?: string | null;
  onNavigateToAiSettings?: () => void;
}) {
  const transport = useTuulikTransport();
  const maybeRouter = useRouter({ warn: false }) as
    | ReturnType<typeof useRouter>
    | undefined;
  const [progress, setProgress] = useState<BatchTriageProgressEvent | null>(() =>
    getBatchTriageProgressSnapshot(),
  );
  const [isStarting, setIsStarting] = useState(false);
  const activeJobIdRef = useRef<string | null>(
    getBatchTriageProgressSnapshot()?.jobId ?? null,
  );

  const navigateToAiSettings = useCallback(() => {
    if (options?.onNavigateToAiSettings) {
      options.onNavigateToAiSettings();
      return;
    }
    if (maybeRouter?.navigate) {
      void maybeRouter.navigate({
        to: "/settings",
        search: { tab: "ai" },
      });
    }
  }, [maybeRouter, options]);

  useEffect(() => {
    let active = true;

    if (transport.getBatchTriageStatus) {
      void transport
        .getBatchTriageStatus()
        .then((status) => {
          if (!active) {
            return;
          }
          if (status.running && status.jobId) {
            const next: BatchTriageProgressEvent = {
              jobId: status.jobId,
              processed: status.processed,
              total: status.total,
              succeeded: status.succeeded,
              failed: status.failed,
              done: false,
              cancelled: false,
              error: null,
            };
            activeJobIdRef.current = status.jobId;
            setBatchTriageProgressSnapshot(next);
            setProgress(next);
          } else {
            activeJobIdRef.current = null;
            setBatchTriageProgressSnapshot(null);
            setProgress(null);
          }
        })
        .catch(() => {});
    }

    const unsubscribe = subscribeBatchTriageProgress((evt) => {
      if (evt.done) {
        if (activeJobIdRef.current === evt.jobId) {
          activeJobIdRef.current = null;
        }
        setBatchTriageProgressSnapshot(null);
        setProgress(null);
        if (!claimBatchTriageTerminalToast(evt.jobId)) {
          return;
        }
        if (evt.cancelled) {
          toast.add({
            type: "info",
            title: i18n.t("sync:toolbar.batchTriageCancelled"),
          });
        } else if (evt.error && evt.succeeded === 0) {
          toast.add({
            type: "error",
            title: i18n.t("sync:toolbar.batchTriagePartialTitle"),
            description: i18n.t("sync:toolbar.batchTriageCompletedWithErrorDesc", {
              processed: evt.processed,
              succeeded: evt.succeeded,
              failed: evt.failed,
              error: evt.error,
            }),
          });
        } else if (evt.failed > 0) {
          toast.add({
            type: "warning",
            title: i18n.t("sync:toolbar.batchTriagePartialTitle"),
            description: evt.error
              ? i18n.t("sync:toolbar.batchTriageCompletedWithErrorDesc", {
                  processed: evt.processed,
                  succeeded: evt.succeeded,
                  failed: evt.failed,
                  error: evt.error,
                })
              : i18n.t("sync:toolbar.batchTriageCompletedDesc", {
                  processed: evt.processed,
                  succeeded: evt.succeeded,
                  failed: evt.failed,
                }),
          });
        } else {
          toast.add({
            type: "success",
            title: i18n.t("sync:toolbar.batchTriageCompletedTitle"),
            description: i18n.t("sync:toolbar.batchTriageCompletedDesc", {
              processed: evt.processed,
              succeeded: evt.succeeded,
              failed: evt.failed,
            }),
          });
        }
      } else {
        activeJobIdRef.current = evt.jobId;
        setBatchTriageProgressSnapshot(evt);
        setProgress(evt);
      }
    });

    return () => {
      active = false;
      unsubscribe();
    };
  }, [transport]);

  const accountId = options?.accountId;

  const startBatchTriage = useCallback(
    async (scopeOrIncludeAll: BatchTriageScope | boolean) => {
      if (isStarting || progress !== null) {
        return;
      }
      if (!transport.triageAllMessages) {
        return;
      }
      const scope: BatchTriageScope =
        typeof scopeOrIncludeAll === "boolean"
          ? scopeOrIncludeAll
            ? "all"
            : "unclassified"
          : scopeOrIncludeAll;
      setIsStarting(true);
      try {
        const res = await transport.triageAllMessages({
          accountId: accountId ?? undefined,
          scope,
          includeAlreadyTriaged: scope === "all",
        });
        if (!res.aiConfigured) {
          toast.add({
            type: "warning",
            timeout: 10_000,
            title: i18n.t("sync:toolbar.batchTriageAiMissingTitle"),
            description: res.message,
            actionProps: {
              children: i18n.t("sync:toolbar.batchTriageAiMissingAction"),
              onClick: navigateToAiSettings,
            },
          });
          return;
        }
        if (!res.started) {
          toast.add({
            type: "info",
            title: i18n.t("sync:toolbar.batchTriageEmptyTitle"),
            description: res.message,
          });
          return;
        }
        if (res.jobId) {
          const initial: BatchTriageProgressEvent = {
            jobId: res.jobId,
            processed: 0,
            total: res.total,
            succeeded: 0,
            failed: 0,
            done: false,
            cancelled: false,
            error: null,
          };
          activeJobIdRef.current = res.jobId;
          setBatchTriageProgressSnapshot(initial);
          setProgress(initial);
        }
      } catch (error) {
        toast.add({
          type: "error",
          title: i18n.t("sync:toolbar.batchTriageStartFailed"),
          description: error instanceof Error ? error.message : String(error),
        });
      } finally {
        setIsStarting(false);
      }
    },
    [
      accountId,
      isStarting,
      navigateToAiSettings,
      progress,
      transport,
    ],
  );

  const cancelBatchTriage = useCallback(async () => {
    if (!transport.cancelBatchTriage) {
      toast.add({
        type: "info",
        title: i18n.t("sync:toolbar.batchTriageCancelNone"),
      });
      return;
    }
    try {
      const res = await transport.cancelBatchTriage();
      const jobId = activeJobIdRef.current;
      activeJobIdRef.current = null;
      setBatchTriageProgressSnapshot(null);
      setProgress(null);
      if (res.cancelled) {
        if (jobId) {
          claimBatchTriageTerminalToast(jobId);
        }
        toast.add({
          type: "info",
          title: i18n.t("sync:toolbar.batchTriageCancelled"),
        });
      } else {
        toast.add({
          type: "info",
          title: i18n.t("sync:toolbar.batchTriageCancelNone"),
        });
      }
    } catch (err) {
      toast.add({
        type: "error",
        title: i18n.t("sync:toolbar.batchTriageCancelFailed"),
        description: err instanceof Error ? err.message : undefined,
      });
    }
  }, [transport]);

  return {
    progress,
    isStarting,
    isRunning: progress !== null,
    startBatchTriage,
    cancelBatchTriage,
  };
}
