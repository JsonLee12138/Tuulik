import type { ReportDiagnosticEventInput, TuulikTransport } from "@/services/transport";

const DEDUP_WINDOW_MS = 5 * 60 * 1000;
const recentFingerprints = new Map<string, number>();

export interface A2uiValidationMeta {
  component: string;
  issuePaths: string;
  issueCodes: string;
}

/**
 * Extract non-PII structural metadata from `@a2ui/web_core` / Zod error strings.
 * Never returns raw payload values, prompts, subjects, or email addresses.
 */
export function extractA2uiValidationMeta(errorText: string): A2uiValidationMeta {
  const compMatch = /component\s+'([A-Za-z0-9_]+)'/i.exec(errorText);
  const disallowedMatch = /disallowed\s+component:\s*([A-Za-z0-9_]+)/i.exec(errorText);
  const component = compMatch?.[1] ?? disallowedMatch?.[1] ?? "unknown";

  const pathMatches = Array.from(
    errorText.matchAll(/\b([a-zA-Z_][a-zA-Z0-9_.]*(?:\.\d+)?)\s*:/g),
    (m) => m[1] ?? "",
  ).filter(Boolean);

  const uniquePaths = Array.from(new Set(pathMatches)).slice(0, 5);
  const issueCodes: string[] = [];

  if (/expected\s+string/i.test(errorText)) {
    issueCodes.push("expected_string");
  }

  if (/expected\s+object/i.test(errorText)) {
    issueCodes.push("expected_object");
  }

  if (/expected\s+array/i.test(errorText)) {
    issueCodes.push("expected_array");
  }

  if (/uax\s*#?31/i.test(errorText)) {
    issueCodes.push("invalid_identifier");
  }

  if (/disallowed\s+component/i.test(errorText)) {
    issueCodes.push("disallowed_component");
  }

  if (/missing\s+createsurface/i.test(errorText)) {
    issueCodes.push("missing_create_surface");
  }

  if (/version/i.test(errorText)) {
    issueCodes.push("invalid_version");
  }

  if (/unrecognized\s+key/i.test(errorText)) {
    issueCodes.push("unrecognized_keys");
  }

  if (/invalid\s+enum\s+value/i.test(errorText)) {
    issueCodes.push("invalid_enum_value");
  }

  return {
    component,
    issuePaths: uniquePaths.join(",") || "unknown",
    issueCodes: issueCodes.join(",") || "validation_error",
  };
}

/**
 * Report an allowlisted, PII-free diagnostic event through the single Rust IPC
 * egress (respecting user privacy toggle and 5-minute client-side dedup).
 * Never throws and never surfaces errors to end users.
 */
export function reportDiagnostic(
  transport: TuulikTransport,
  input: ReportDiagnosticEventInput,
): void {
  const fingerprint = input.fingerprint ?? `${input.code}:${input.tags?.component ?? "app"}`;
  const now = Date.now();
  const prev = recentFingerprints.get(fingerprint);

  if (prev !== undefined && now - prev < DEDUP_WINDOW_MS) {
    return;
  }

  recentFingerprints.set(fingerprint, now);

  if (recentFingerprints.size > 128) {
    for (const [key, ts] of recentFingerprints) {
      if (now - ts >= DEDUP_WINDOW_MS) {
        recentFingerprints.delete(key);
      }
    }
  }

  console.warn(`[diagnostic:${input.code}]`, input.message, input.tags ?? {});

  if (!transport.reportDiagnosticEvent) {
    return;
  }

  void transport.reportDiagnosticEvent(input).catch(() => {
    // Diagnostics must never disrupt user workflows.
  });
}
