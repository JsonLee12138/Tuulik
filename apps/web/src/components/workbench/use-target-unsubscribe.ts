import { useCallback, useEffect, useRef, useState } from "react";
import { i18n } from "@/lib/i18n";
import { useUnsubscribeSender } from "@/services/queries/cleanup";
import { sanitizeCredentialError } from "@/services/queries/credentials";
import type { UnsubscribeSenderResult } from "@/services/transport";

export interface UseTargetUnsubscribeResult {
  result: UnsubscribeSenderResult | null;
  error: string | null;
  isPending: boolean;
  trigger: () => Promise<void>;
  dismiss: () => void;
}

/**
 * Target-scoped unsubscribe mutation helper that resets banner state immediately
 * when the target message or surrounding scope changes and drops stale async
 * responses from superseded requests.
 */
export function useTargetUnsubscribe(
  targetMessageId: string | null,
  scopeKey?: string | number,
): UseTargetUnsubscribeResult {
  const { mutateAsync } = useUnsubscribeSender();
  const targetIdentity = `${targetMessageId ?? ""}\0${scopeKey ?? ""}`;
  const [trackedIdentity, setTrackedIdentity] = useState(targetIdentity);
  const [result, setResult] = useState<UnsubscribeSenderResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pendingSeq, setPendingSeq] = useState<number | null>(null);

  const activeIdentityRef = useRef(targetIdentity);
  const seqRef = useRef(0);
  const inFlightRef = useRef(false);

  if (trackedIdentity !== targetIdentity) {
    setTrackedIdentity(targetIdentity);
    setResult(null);
    setError(null);
    setPendingSeq(null);
  }

  useEffect(() => {
    activeIdentityRef.current = targetIdentity;
    seqRef.current += 1;
    inFlightRef.current = false;
    return () => {
      seqRef.current += 1;
    };
  }, [targetIdentity]);

  const dismiss = useCallback(() => {
    setResult(null);
    setError(null);
  }, []);

  const trigger = useCallback(async () => {
    if (!targetMessageId || pendingSeq !== null || inFlightRef.current) {
      return;
    }

    const capturedTargetId = targetMessageId;
    const capturedIdentity = targetIdentity;
    const seq = seqRef.current + 1;
    seqRef.current = seq;
    inFlightRef.current = true;
    setPendingSeq(seq);
    setError(null);
    setResult(null);

    try {
      const response = await mutateAsync({
        messageId: capturedTargetId,
      });
      if (
        activeIdentityRef.current === capturedIdentity &&
        seqRef.current === seq
      ) {
        setResult(response);
      }
    } catch (err) {
      if (
        activeIdentityRef.current === capturedIdentity &&
        seqRef.current === seq
      ) {
        setError(
          sanitizeCredentialError(
            err,
            undefined,
            i18n.t("reading:unsubscribe.requestFallback"),
          ),
        );
      }
    } finally {
      if (
        activeIdentityRef.current === capturedIdentity &&
        seqRef.current === seq
      ) {
        inFlightRef.current = false;
        setPendingSeq((current) => (current === seq ? null : current));
      }
    }
  }, [mutateAsync, pendingSeq, targetIdentity, targetMessageId]);

  return {
    result,
    error,
    isPending: pendingSeq !== null,
    trigger,
    dismiss,
  };
}
